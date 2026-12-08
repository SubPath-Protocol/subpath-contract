#![no_std]

mod errors;
mod events;
mod storage;
mod types;

#[cfg(test)]
mod test;

use crate::errors::Error;
use crate::types::{Plan, Subscription, SubscriptionStatus};
use soroban_sdk::{contract, contractimpl, Address, Env};

#[contract]
pub struct SubPathContract;

#[contractimpl]
impl SubPathContract {
    pub fn initialize(env: Env) -> Result<(), Error> {
        if storage::is_initialized(&env) {
            return Err(Error::AlreadyInitialized);
        }
        storage::set_initialized(&env);
        storage::set_plan_counter(&env, 1);
        Ok(())
    }

    pub fn create_plan(
        env: Env,
        merchant: Address,
        token: Address,
        amount: i128,
        cycle_seconds: u64,
        max_subscribers: Option<u32>,
    ) -> Result<u64, Error> {
        merchant.require_auth();

        if !storage::is_initialized(&env) {
            return Err(Error::NotInitialized);
        }

        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        if cycle_seconds == 0 {
            return Err(Error::InvalidCycle);
        }
        if max_subscribers == Some(0) {
            return Err(Error::InvalidMaxSubscribers);
        }

        // Every validation above runs before the counter or any plan entry is touched.
        let plan_id = storage::get_plan_counter(&env);
        let plan = Plan {
            merchant: merchant.clone(),
            token,
            amount,
            cycle_seconds,
            max_subscribers,
            active_subscribers: 0,
        };

        storage::set_plan(&env, plan_id, &plan);
        storage::set_plan_counter(&env, plan_id + 1);

        events::plan_add(&env, merchant, plan_id);
        Ok(plan_id)
    }

    pub fn subscribe(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error> {
        subscriber.require_auth();

        let mut plan = storage::get_plan(&env, plan_id).ok_or(Error::PlanNotFound)?;

        let next_billing_time = env.ledger().timestamp().saturating_add(plan.cycle_seconds);

        if let Some(existing_sub) = storage::get_subscription(&env, subscriber.clone(), plan_id) {
            if existing_sub.status == SubscriptionStatus::Active {
                return Err(Error::AlreadySubscribed);
            }
            if existing_sub.status == SubscriptionStatus::Paused {
                return Err(Error::SubscriptionPaused);
            }
        }

        if let Some(max) = plan.max_subscribers {
            if plan.active_subscribers >= max {
                return Err(Error::PlanCapacityReached);
            }
        }
        let next_active = plan
            .active_subscribers
            .checked_add(1)
            .ok_or(Error::PlanCapacityReached)?;

        let sub = Subscription {
            subscriber: subscriber.clone(),
            plan_id,
            next_billing_time,
            status: SubscriptionStatus::Active,
        };

        // Execute first payment before committing capacity/subscription state
        let token_client = soroban_sdk::token::Client::new(&env, &plan.token);
        token_client.transfer(&subscriber, &plan.merchant, &plan.amount);

        plan.active_subscribers = next_active;
        storage::set_plan(&env, plan_id, &plan);
        storage::set_subscription(&env, subscriber.clone(), plan_id, &sub);

        events::sub_new(&env, subscriber, plan_id);
        events::sub_capacity_updated(&env, plan_id, plan.active_subscribers, plan.max_subscribers);
        Ok(())
    }

    pub fn cancel_subscription(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error> {
        subscriber.require_auth();

        let mut sub = storage::get_subscription(&env, subscriber.clone(), plan_id)
            .ok_or(Error::SubscriptionNotFound)?;

        if sub.status == SubscriptionStatus::Canceled {
            // Idempotent: a second cancellation succeeds without touching the counter or
            // emitting events, so retry/cleanup flows keep working as before.
            return Ok(());
        }

        let mut plan = storage::get_plan(&env, plan_id).ok_or(Error::PlanNotFound)?;
        // A missing slot means the persisted counter drifted from the subscription set;
        // surface it as a typed error instead of trapping the caller's transaction.
        let next_active = plan
            .active_subscribers
            .checked_sub(1)
            .ok_or(Error::CounterUnderflow)?;

        sub.status = SubscriptionStatus::Canceled;
        plan.active_subscribers = next_active;
        storage::set_subscription(&env, subscriber.clone(), plan_id, &sub);
        storage::set_plan(&env, plan_id, &plan);

        events::sub_end(&env, subscriber, plan_id);
        events::sub_capacity_updated(&env, plan_id, plan.active_subscribers, plan.max_subscribers);
        Ok(())
    }

    pub fn pause_subscription(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error> {
        subscriber.require_auth();

        let mut sub = storage::get_subscription(&env, subscriber.clone(), plan_id)
            .ok_or(Error::SubscriptionNotFound)?;

        if sub.status == SubscriptionStatus::Canceled {
            return Err(Error::SubscriptionCanceled);
        }

        sub.status = SubscriptionStatus::Paused;
        storage::set_subscription(&env, subscriber.clone(), plan_id, &sub);

        events::sub_pause(&env, subscriber, plan_id);
        // Occupancy is unchanged, but the lifecycle event stream stays complete for indexers.
        // A missing plan entry is an orphaned subscription: pause still succeeds, and the
        // capacity event is skipped instead of turning this into a new failure mode.
        if let Some(plan) = storage::get_plan(&env, plan_id) {
            events::sub_capacity_updated(
                &env,
                plan_id,
                plan.active_subscribers,
                plan.max_subscribers,
            );
        }
        Ok(())
    }

    pub fn resume_subscription(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error> {
        subscriber.require_auth();

        let mut sub = storage::get_subscription(&env, subscriber.clone(), plan_id)
            .ok_or(Error::SubscriptionNotFound)?;

        if sub.status == SubscriptionStatus::Canceled {
            return Err(Error::SubscriptionCanceled);
        }

        sub.status = SubscriptionStatus::Active;
        storage::set_subscription(&env, subscriber.clone(), plan_id, &sub);

        events::sub_resume(&env, subscriber, plan_id);
        // See `pause_subscription`: an orphaned subscription still resumes, without the event.
        if let Some(plan) = storage::get_plan(&env, plan_id) {
            events::sub_capacity_updated(
                &env,
                plan_id,
                plan.active_subscribers,
                plan.max_subscribers,
            );
        }
        Ok(())
    }

    pub fn execute_billing(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error> {
        let mut sub = storage::get_subscription(&env, subscriber.clone(), plan_id)
            .ok_or(Error::SubscriptionNotFound)?;

        if sub.status == SubscriptionStatus::Canceled {
            return Err(Error::SubscriptionCanceled);
        }
        if sub.status == SubscriptionStatus::Paused {
            return Err(Error::SubscriptionPaused);
        }

        if env.ledger().timestamp() < sub.next_billing_time {
            return Err(Error::BillingTooEarly);
        }

        let plan = storage::get_plan(&env, plan_id).ok_or(Error::PlanNotFound)?;

        // Pull funds via allowance
        let token_client = soroban_sdk::token::Client::new(&env, &plan.token);
        token_client.transfer_from(
            &env.current_contract_address(),
            &subscriber,
            &plan.merchant,
            &plan.amount,
        );

        sub.next_billing_time = sub.next_billing_time.saturating_add(plan.cycle_seconds);
        storage::set_subscription(&env, subscriber.clone(), plan_id, &sub);

        events::sub_billed(&env, subscriber, plan_id);
        Ok(())
    }

    pub fn get_plan(env: Env, plan_id: u64) -> Option<Plan> {
        storage::get_plan(&env, plan_id)
    }

    pub fn get_subscription(env: Env, subscriber: Address, plan_id: u64) -> Option<Subscription> {
        storage::get_subscription(&env, subscriber, plan_id)
    }

    pub fn next_plan_id(env: Env) -> u64 {
        storage::get_plan_counter(&env)
    }
}
