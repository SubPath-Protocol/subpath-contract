#![allow(deprecated)]
use soroban_sdk::{symbol_short, Address, Env};

pub fn plan_add(env: &Env, merchant: Address, plan_id: u64) {
    env.events()
        .publish((symbol_short!("plan_add"), merchant), plan_id);
}

pub fn sub_new(env: &Env, subscriber: Address, plan_id: u64) {
    env.events()
        .publish((symbol_short!("sub_new"), subscriber), plan_id);
}

pub fn sub_end(env: &Env, subscriber: Address, plan_id: u64) {
    env.events()
        .publish((symbol_short!("sub_end"), subscriber), plan_id);
}

pub fn sub_billed(env: &Env, subscriber: Address, plan_id: u64) {
    env.events().publish(
        (soroban_sdk::Symbol::new(env, "sub_billed"), subscriber),
        plan_id,
    );
}

pub fn sub_pause(env: &Env, subscriber: Address, plan_id: u64) {
    env.events().publish(
        (soroban_sdk::Symbol::new(env, "sub_pause"), subscriber),
        plan_id,
    );
}

pub fn sub_resume(env: &Env, subscriber: Address, plan_id: u64) {
    env.events().publish(
        (soroban_sdk::Symbol::new(env, "sub_resume"), subscriber),
        plan_id,
    );
}

pub fn sub_capacity_updated(
    env: &Env,
    plan_id: u64,
    active_subscribers: u32,
    max_subscribers: Option<u32>,
) {
    // The name exceeds the `symbol_short!` 9-character limit, so this topic uses a heap `Symbol`
    // and costs more to encode than the short-symbol events above.
    env.events().publish(
        (
            soroban_sdk::Symbol::new(env, "sub_capacity_updated"),
            plan_id,
        ),
        (active_subscribers, max_subscribers),
    );
}
