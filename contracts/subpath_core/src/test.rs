#![cfg(test)]

use crate::errors::Error;
use crate::types::SubscriptionStatus;
use crate::{SubPathContract, SubPathContractClient};
use soroban_sdk::{
    symbol_short,
    testutils::{Address as _, Events, Ledger},
    token, vec, Address, Env, IntoVal, Symbol,
};

fn setup<'a>(
    env: &'a Env,
) -> (
    SubPathContractClient<'a>,
    token::StellarAssetClient<'a>,
    Address,
    Address,
    Address,
    Address,
) {
    env.mock_all_auths();

    let contract_id = env.register(SubPathContract, ());
    let client = SubPathContractClient::new(env, &contract_id);

    let merchant = Address::generate(env);
    let subscriber = Address::generate(env);
    let executor = Address::generate(env);
    let admin = Address::generate(env);

    let token_contract = env.register_stellar_asset_contract_v2(admin.clone());
    let token = token::StellarAssetClient::new(env, &token_contract.address());

    (client, token, merchant, subscriber, executor, admin)
}

#[test]
fn test_initialization() {
    let env = Env::default();
    let (client, _, _, _, _, _) = setup(&env);

    // First init
    client.initialize();

    // Repeat init should fail
    let res = client.try_initialize();
    assert!(res.is_err());
}

#[test]
fn test_plan_create_success() {
    let env = Env::default();
    let (client, token, merchant, _, _, _) = setup(&env);
    client.initialize();

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    assert_eq!(plan_id, 1);

    let plan = client.get_plan(&1).unwrap();
    assert_eq!(plan.merchant, merchant);
    assert_eq!(plan.amount, 1000);
    assert_eq!(plan.cycle_seconds, 2592000);
    assert_eq!(plan.max_subscribers, None);
    assert_eq!(plan.active_subscribers, 0);
}

#[test]
fn test_plan_create_invalid_amount() {
    let env = Env::default();
    let (client, token, merchant, _, _, _) = setup(&env);
    client.initialize();

    let res = client.try_create_plan(&merchant, &token.address, &0, &2592000, &None);
    assert!(res.is_err());

    let res2 = client.try_create_plan(&merchant, &token.address, &-100, &2592000, &None);
    assert!(res2.is_err());
}

#[test]
fn test_plan_create_invalid_cycle() {
    let env = Env::default();
    let (client, token, merchant, _, _, _) = setup(&env);
    client.initialize();

    let res = client.try_create_plan(&merchant, &token.address, &1000, &0, &None);
    assert!(res.is_err());
}

#[test]
fn test_subscription_success() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();

    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);

    let initial_timestamp = env.ledger().timestamp();

    client.subscribe(&subscriber, &plan_id);

    let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub.subscriber, subscriber);
    assert_eq!(sub.plan_id, plan_id);
    assert_eq!(sub.status, SubscriptionStatus::Active);
    assert_eq!(sub.next_billing_time, initial_timestamp + 2592000);

    assert_eq!(token.balance(&subscriber), 9000);
    assert_eq!(token.balance(&merchant), 1000);
}

#[test]
fn test_subscription_duplicate() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);

    client.subscribe(&subscriber, &plan_id);
    let res = client.try_subscribe(&subscriber, &plan_id);
    assert!(res.is_err());
}

#[test]
fn test_subscription_cancel() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    client.cancel_subscription(&subscriber, &plan_id);
    let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub.status, SubscriptionStatus::Canceled);
}

#[test]
fn test_billing_success() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);
    token.approve(&subscriber, &client.address, &10000, &2000000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    let sub1 = client.get_subscription(&subscriber, &plan_id).unwrap();

    env.ledger()
        .with_mut(|l| l.timestamp = sub1.next_billing_time);

    client.execute_billing(&subscriber, &plan_id);

    assert_eq!(token.balance(&subscriber), 8000);
    assert_eq!(token.balance(&merchant), 2000);

    let sub2 = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub2.next_billing_time, sub1.next_billing_time + 2592000);
}

#[test]
fn test_billing_too_early() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    let res = client.try_execute_billing(&subscriber, &plan_id);
    assert!(res.is_err());
}

#[test]
fn test_billing_canceled() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);
    client.cancel_subscription(&subscriber, &plan_id);

    let sub1 = client.get_subscription(&subscriber, &plan_id).unwrap();
    env.ledger()
        .with_mut(|l| l.timestamp = sub1.next_billing_time);

    let res = client.try_execute_billing(&subscriber, &plan_id);
    assert!(res.is_err());
}

#[test]
fn test_billing_late() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);
    token.approve(&subscriber, &client.address, &10000, &2000000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    let sub1 = client.get_subscription(&subscriber, &plan_id).unwrap();

    env.ledger()
        .with_mut(|l| l.timestamp = sub1.next_billing_time + 3000000);

    client.execute_billing(&subscriber, &plan_id);

    assert_eq!(token.balance(&subscriber), 8000);

    let sub2 = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub2.next_billing_time, sub1.next_billing_time + 2592000);
}

#[test]
fn test_pause_and_resume() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);
    token.approve(&subscriber, &client.address, &10000, &2000000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    client.pause_subscription(&subscriber, &plan_id);
    let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub.status, SubscriptionStatus::Paused);

    let sub_time = sub.next_billing_time;
    env.ledger().with_mut(|l| l.timestamp = sub_time);

    let res = client.try_execute_billing(&subscriber, &plan_id);
    assert!(res.is_err());

    client.resume_subscription(&subscriber, &plan_id);
    let sub_resumed = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub_resumed.status, SubscriptionStatus::Active);

    client.execute_billing(&subscriber, &plan_id);
    assert_eq!(token.balance(&subscriber), 8000);
}

struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        let mut z = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.state = z;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn range_u64(&mut self, min: u64, max_inclusive: u64) -> u64 {
        let span = max_inclusive - min + 1;
        min + (self.next_u64() % span)
    }
}

#[test]
fn test_property_rollover_monotonic_and_integer_multiples() {
    let mut rng = DeterministicRng::new(0x50B9_A740_C0DE_0003);

    for _case in 0..32 {
        let env = Env::default();
        let (client, token, merchant, subscriber, _, _) = setup(&env);
        client.initialize();

        let initial_ts = rng.range_u64(0, 10_000_000_000);
        let cycle_seconds = rng.range_u64(1, 31_536_000);
        let steps = rng.range_u64(1, 10);
        let amount: i128 = i128::from(rng.range_u64(1, 10_000));

        let total_needed = amount * i128::from(steps + 2);
        token.mint(&subscriber, &total_needed);
        token.approve(&subscriber, &client.address, &total_needed, &2_000_000);

        env.ledger().with_mut(|l| l.timestamp = initial_ts);

        let plan_id = client.create_plan(&merchant, &token.address, &amount, &cycle_seconds, &None);
        client.subscribe(&subscriber, &plan_id);

        let sub_init = client.get_subscription(&subscriber, &plan_id).unwrap();
        let anchor_next_billing = initial_ts + cycle_seconds;
        assert_eq!(sub_init.next_billing_time, anchor_next_billing);

        let mut prev_next_billing = sub_init.next_billing_time;

        for step in 1..=steps {
            // 1 second before scheduled billing time must always be rejected
            let early_ts = prev_next_billing - 1;
            env.ledger().with_mut(|l| l.timestamp = early_ts);
            assert!(client.try_execute_billing(&subscriber, &plan_id).is_err());

            // Execute billing with arbitrary late jitter (from 0 up to 3x cycle_seconds)
            let jitter = rng.range_u64(0, cycle_seconds.saturating_mul(3));
            let exec_ts = prev_next_billing.saturating_add(jitter);
            env.ledger().with_mut(|l| l.timestamp = exec_ts);

            client.execute_billing(&subscriber, &plan_id);

            let sub_now = client.get_subscription(&subscriber, &plan_id).unwrap();

            // Invariant 1: Strict monotonicity
            assert!(sub_now.next_billing_time > prev_next_billing);

            // Invariant 2: Exact step increment of cycle_seconds
            assert_eq!(sub_now.next_billing_time - prev_next_billing, cycle_seconds);

            // Invariant 3: Cumulative delta from initial anchor is an exact integer multiple
            let cumulative_delta = sub_now.next_billing_time - anchor_next_billing;
            assert_eq!(cumulative_delta, step * cycle_seconds);
            assert_eq!((sub_now.next_billing_time - initial_ts) % cycle_seconds, 0);

            prev_next_billing = sub_now.next_billing_time;
        }

        // Conservation of funds across initial subscription + `steps` rollovers
        let expected_paid = amount * i128::from(steps + 1);
        assert_eq!(token.balance(&merchant), expected_paid);
        assert_eq!(token.balance(&subscriber), total_needed - expected_paid);
    }
}

#[test]
fn test_property_multi_cycle_lapse_catchup_and_window_rollover() {
    let mut rng = DeterministicRng::new(0xCA7C_4090_0000_0003);

    for _case in 0..16 {
        let env = Env::default();
        let (client, token, merchant, subscriber, _, _) = setup(&env);
        client.initialize();

        let initial_ts = rng.range_u64(1_000, 1_000_000_000);
        let cycle_seconds = rng.range_u64(60, 86_400);
        let elapsed_cycles = rng.range_u64(2, 12);
        let partial_offset = rng.range_u64(0, cycle_seconds - 1);
        let amount: i128 = 500;

        let total_mint = amount * i128::from(elapsed_cycles + 5);
        token.mint(&subscriber, &total_mint);
        token.approve(&subscriber, &client.address, &total_mint, &2_000_000);

        env.ledger().with_mut(|l| l.timestamp = initial_ts);

        let plan_id = client.create_plan(&merchant, &token.address, &amount, &cycle_seconds, &None);
        client.subscribe(&subscriber, &plan_id);

        let sub0 = client.get_subscription(&subscriber, &plan_id).unwrap();
        let scheduled_first = sub0.next_billing_time;

        // Jump `now` many cycles past the scheduled `next_billing_time`
        let late_now = scheduled_first + elapsed_cycles * cycle_seconds + partial_offset;
        env.ledger().with_mut(|l| l.timestamp = late_now);

        // Exactly `elapsed_cycles + 1` catch-up executions are due at `late_now`
        for catchup_idx in 1..=(elapsed_cycles + 1) {
            client.execute_billing(&subscriber, &plan_id);
            let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
            assert_eq!(
                sub.next_billing_time,
                scheduled_first + catchup_idx * cycle_seconds
            );
        }

        // After catching up to the current window, `next_billing_time > late_now`
        let sub_caught_up = client.get_subscription(&subscriber, &plan_id).unwrap();
        assert!(sub_caught_up.next_billing_time > late_now);
        assert!(
            sub_caught_up.next_billing_time - late_now <= cycle_seconds,
            "next_billing_time must land within one cycle after catching up"
        );

        // Any further billing attempt at the same `late_now` must fail with BillingTooEarly
        assert!(client.try_execute_billing(&subscriber, &plan_id).is_err());
    }
}

#[test]
fn test_edge_minimum_cycle_one_second() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();

    token.mint(&subscriber, &10_000);
    token.approve(&subscriber, &client.address, &10_000, &2_000_000);

    let start_ts = 1_700_000_000u64;
    env.ledger().with_mut(|l| l.timestamp = start_ts);

    let plan_id = client.create_plan(&merchant, &token.address, &100, &1, &None);
    client.subscribe(&subscriber, &plan_id);

    for step in 1..=5u64 {
        let due_ts = start_ts + step;
        env.ledger().with_mut(|l| l.timestamp = due_ts - 1);
        assert!(client.try_execute_billing(&subscriber, &plan_id).is_err());

        env.ledger().with_mut(|l| l.timestamp = due_ts);
        client.execute_billing(&subscriber, &plan_id);

        let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
        assert_eq!(sub.next_billing_time, start_ts + step + 1);
    }
}

#[test]
fn test_edge_u64_max_cycle_and_timestamp_saturation_safety() {
    // Case 1: cycle_seconds == u64::MAX starting at timestamp 0
    {
        let env = Env::default();
        let (client, token, merchant, subscriber, _, _) = setup(&env);
        client.initialize();

        token.mint(&subscriber, &10_000);
        token.approve(&subscriber, &client.address, &10_000, &2_000_000);

        env.ledger().with_mut(|l| l.timestamp = 0);
        let plan_id = client.create_plan(&merchant, &token.address, &1_000, &u64::MAX, &None);
        client.subscribe(&subscriber, &plan_id);

        let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
        assert_eq!(sub.next_billing_time, u64::MAX);

        env.ledger().with_mut(|l| l.timestamp = u64::MAX - 1);
        assert!(client.try_execute_billing(&subscriber, &plan_id).is_err());

        env.ledger().with_mut(|l| l.timestamp = u64::MAX);
        client.execute_billing(&subscriber, &plan_id);

        let sub_after = client.get_subscription(&subscriber, &plan_id).unwrap();
        assert_eq!(sub_after.next_billing_time, u64::MAX);
    }

    // Case 2: timestamp near u64::MAX with standard cycle_seconds saturates without overflow
    let boundary_cases: &[(u64, u64)] = &[
        (u64::MAX - 2_592_000, 2_592_000),
        (u64::MAX - 2_592_000 + 1, 2_592_000),
        (u64::MAX - 1, 1),
        (u64::MAX - 1, u64::MAX),
        (u64::MAX, 1),
        (u64::MAX, u64::MAX),
    ];

    for &(initial_ts, cycle_seconds) in boundary_cases {
        let env = Env::default();
        let (client, token, merchant, subscriber, _, _) = setup(&env);
        client.initialize();

        token.mint(&subscriber, &10_000);
        token.approve(&subscriber, &client.address, &10_000, &2_000_000);

        env.ledger().with_mut(|l| l.timestamp = initial_ts);
        let plan_id = client.create_plan(&merchant, &token.address, &1_000, &cycle_seconds, &None);
        client.subscribe(&subscriber, &plan_id);

        let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
        let expected_first = initial_ts.saturating_add(cycle_seconds);
        assert_eq!(sub.next_billing_time, expected_first);

        env.ledger().with_mut(|l| l.timestamp = u64::MAX);
        client.execute_billing(&subscriber, &plan_id);

        let sub_after = client.get_subscription(&subscriber, &plan_id).unwrap();
        assert_eq!(
            sub_after.next_billing_time,
            expected_first.saturating_add(cycle_seconds)
        );
        assert_eq!(sub_after.next_billing_time, u64::MAX);
    }
}

#[test]
fn test_plan_create_before_initialization_fails() {
    let env = Env::default();
    let (client, token, merchant, _, _, _) = setup(&env);
    // Intentionally do NOT call client.initialize()

    let res = client.try_create_plan(&merchant, &token.address, &1000, &2592000, &None);
    assert_eq!(res, Err(Ok(crate::errors::Error::NotInitialized)));
}

#[test]
fn test_plan_counter_monotonic_and_non_overwriting() {
    let env = Env::default();
    let (client, token, merchant, _, _, _) = setup(&env);
    client.initialize();

    let plan1 = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    assert_eq!(plan1, 1);

    let plan2 = client.create_plan(&merchant, &token.address, &2000, &86400, &None);
    assert_eq!(plan2, 2);

    let plan3 = client.create_plan(&merchant, &token.address, &5000, &604800, &None);
    assert_eq!(plan3, 3);

    // Verify each plan remains distinct and intact
    let p1 = client.get_plan(&1).unwrap();
    assert_eq!(p1.amount, 1000);
    let p2 = client.get_plan(&2).unwrap();
    assert_eq!(p2.amount, 2000);
    let p3 = client.get_plan(&3).unwrap();
    assert_eq!(p3.amount, 5000);

    // Re-initialization attempt must fail and preserve counter
    let re_init = client.try_initialize();
    assert!(re_init.is_err());
    assert_eq!(client.next_plan_id(), 4);
}

#[test]
fn test_subscribe_while_paused_rejected() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    client.pause_subscription(&subscriber, &plan_id);
    let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub.status, SubscriptionStatus::Paused);

    // Attempting to subscribe again while paused must fail with SubscriptionPaused
    let res = client.try_subscribe(&subscriber, &plan_id);
    assert_eq!(res, Err(Ok(crate::errors::Error::SubscriptionPaused)));
}

#[test]
fn test_resubscribe_after_cancel_succeeds() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);
    assert_eq!(token.balance(&subscriber), 9000);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);

    // Cancel active subscription
    client.cancel_subscription(&subscriber, &plan_id);
    let sub_canceled = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub_canceled.status, SubscriptionStatus::Canceled);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 0);

    // Fast-forward time
    env.ledger().with_mut(|l| l.timestamp += 5000000);

    // Re-subscribing creates fresh subscription, increments counter back to 1, and charges new cycle
    client.subscribe(&subscriber, &plan_id);
    let sub_fresh = client.get_subscription(&subscriber, &plan_id).unwrap();
    assert_eq!(sub_fresh.status, SubscriptionStatus::Active);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
    assert_eq!(token.balance(&subscriber), 8000);
    assert_eq!(token.balance(&merchant), 2000);
}

#[test]
fn test_duplicate_billing_in_same_cycle_rejected_by_contract() {
    let env = Env::default();
    let (client, token, merchant, subscriber, _, _) = setup(&env);
    client.initialize();
    token.mint(&subscriber, &10000);
    token.approve(&subscriber, &client.address, &10000, &2000000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&subscriber, &plan_id);

    let sub = client.get_subscription(&subscriber, &plan_id).unwrap();
    env.ledger()
        .with_mut(|l| l.timestamp = sub.next_billing_time);

    // First billing execution succeeds
    client.execute_billing(&subscriber, &plan_id);
    assert_eq!(token.balance(&subscriber), 8000);
    assert_eq!(token.balance(&merchant), 2000);

    // Second immediate billing attempt within same cycle MUST fail with BillingTooEarly
    let duplicate_res = client.try_execute_billing(&subscriber, &plan_id);
    assert_eq!(
        duplicate_res,
        Err(Ok(crate::errors::Error::BillingTooEarly))
    );
    // Balance remains unchanged (no double billing)
    assert_eq!(token.balance(&subscriber), 8000);
    assert_eq!(token.balance(&merchant), 2000);
}

#[test]
fn test_plan_create_with_max_subscribers_and_zero_rejected() {
    let env = Env::default();
    let (client, token, merchant, _, _, _) = setup(&env);
    client.initialize();

    assert_eq!(client.next_plan_id(), 1);
    let zero_res = client.try_create_plan(&merchant, &token.address, &1000, &2592000, &Some(0));
    assert_eq!(zero_res, Err(Ok(Error::InvalidMaxSubscribers)));
    // Validation failure must occur before any storage mutation
    assert_eq!(client.next_plan_id(), 1);
    assert!(client.get_plan(&1).is_none());

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(5));
    let plan = client.get_plan(&plan_id).unwrap();
    assert_eq!(plan.max_subscribers, Some(5));
    assert_eq!(plan.active_subscribers, 0);

    // u32::MAX bound is accepted cleanly
    let max_plan_id =
        client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(u32::MAX));
    let max_plan = client.get_plan(&max_plan_id).unwrap();
    assert_eq!(max_plan.max_subscribers, Some(u32::MAX));
    assert_eq!(max_plan.active_subscribers, 0);
}

#[test]
fn test_subscribe_enforces_max_subscribers_atomically() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    let sub3 = Address::generate(&env);
    token.mint(&sub1, &5000);
    token.mint(&sub2, &5000);
    token.mint(&sub3, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(2));

    client.subscribe(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);

    client.subscribe(&sub2, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 2);

    // Third subscriber hits capacity atomically: error returned, zero funds moved, no subscription stored, no events emitted.
    // `events().all()` is the accumulated buffer for this test environment, so it is scoped to this
    // contract before asserting emptiness; the rejected call must emit neither `sub_new` nor `sub_capacity_updated`.
    let res = client.try_subscribe(&sub3, &plan_id);
    assert_eq!(res, Err(Ok(Error::PlanCapacityReached)));
    assert_eq!(
        env.events()
            .all()
            .filter_by_contract(&client.address)
            .events()
            .len(),
        0,
        "rejected subscribe must not emit any contract events"
    );
    assert_eq!(token.balance(&sub3), 5000);
    assert_eq!(token.balance(&merchant), 2000);
    assert!(client.get_subscription(&sub3, &plan_id).is_none());
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 2);

    // Already-subscribed user on a full plan still gets AlreadySubscribed
    let dup = client.try_subscribe(&sub1, &plan_id);
    assert_eq!(dup, Err(Ok(Error::AlreadySubscribed)));
}

#[test]
fn test_cancel_frees_capacity_for_new_subscriber() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    let sub3 = Address::generate(&env);
    token.mint(&sub1, &5000);
    token.mint(&sub2, &5000);
    token.mint(&sub3, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(2));

    client.subscribe(&sub1, &plan_id);
    client.subscribe(&sub2, &plan_id);
    assert_eq!(
        client.try_subscribe(&sub3, &plan_id),
        Err(Ok(Error::PlanCapacityReached))
    );

    // Voluntary cancellation frees one slot
    client.cancel_subscription(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);

    // New subscriber can now occupy the freed slot
    client.subscribe(&sub3, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 2);
    assert_eq!(
        client.get_subscription(&sub3, &plan_id).unwrap().status,
        SubscriptionStatus::Active
    );

    // Original canceled subscriber cannot re-subscribe while plan is at capacity
    assert_eq!(
        client.try_subscribe(&sub1, &plan_id),
        Err(Ok(Error::PlanCapacityReached))
    );
}

#[test]
fn test_double_cancel_is_idempotent_and_preserves_capacity() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    token.mint(&sub1, &5000);
    token.mint(&sub2, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(2));
    client.subscribe(&sub1, &plan_id);
    client.subscribe(&sub2, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 2);

    client.cancel_subscription(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);

    // Second cancel succeeds idempotently: no counter decrement and no events
    let second_cancel = client.try_cancel_subscription(&sub1, &plan_id);
    assert_eq!(second_cancel, Ok(Ok(())));
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
    assert_eq!(
        env.events()
            .all()
            .filter_by_contract(&client.address)
            .events()
            .len(),
        0,
        "idempotent re-cancel must not emit sub_end or sub_capacity_updated"
    );
}

#[test]
fn test_paused_subscription_retains_slot_and_cancel_frees_slot() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    token.mint(&sub1, &5000);
    token.mint(&sub2, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(1));
    client.subscribe(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);

    // Pausing retains the slot so sub1 can always resume without exceeding max_subscribers
    client.pause_subscription(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
    assert_eq!(
        client.try_subscribe(&sub2, &plan_id),
        Err(Ok(Error::PlanCapacityReached))
    );

    client.resume_subscription(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);

    // Canceling from paused state frees the slot
    client.pause_subscription(&sub1, &plan_id);
    client.cancel_subscription(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 0);

    client.subscribe(&sub2, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
}

#[test]
fn test_capacity_updated_events_emitted_on_lifecycle_changes() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();
    token.mint(&sub1, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(2));
    client.subscribe(&sub1, &plan_id);

    let sub_events = env.events().all().filter_by_contract(&client.address);
    // `filter_by_contract` preserves emission order, which the vectors below rely on.
    let expected_sub = vec![
        &env,
        (
            client.address.clone(),
            (symbol_short!("sub_new"), sub1.clone()).into_val(&env),
            plan_id.into_val(&env),
        ),
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_capacity_updated"), plan_id).into_val(&env),
            (1u32, Some(2u32)).into_val(&env),
        ),
    ];
    assert_eq!(sub_events, expected_sub);

    // Occupancy never exceeds the configured bound (checked after reading the event log,
    // because a contract call replaces the harness's latest-invocation event buffer).
    let plan = client.get_plan(&plan_id).unwrap();
    assert!(plan.active_subscribers <= plan.max_subscribers.unwrap());

    // Pause and resume retain the slot; they still emit sub_capacity_updated with an unchanged count
    client.pause_subscription(&sub1, &plan_id);
    let pause_events = env.events().all().filter_by_contract(&client.address);
    let expected_pause = vec![
        &env,
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_pause"), sub1.clone()).into_val(&env),
            plan_id.into_val(&env),
        ),
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_capacity_updated"), plan_id).into_val(&env),
            (1u32, Some(2u32)).into_val(&env),
        ),
    ];
    assert_eq!(pause_events, expected_pause);

    client.resume_subscription(&sub1, &plan_id);
    let resume_events = env.events().all().filter_by_contract(&client.address);
    let expected_resume = vec![
        &env,
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_resume"), sub1.clone()).into_val(&env),
            plan_id.into_val(&env),
        ),
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_capacity_updated"), plan_id).into_val(&env),
            (1u32, Some(2u32)).into_val(&env),
        ),
    ];
    assert_eq!(resume_events, expected_resume);

    client.cancel_subscription(&sub1, &plan_id);
    let cancel_events = env.events().all().filter_by_contract(&client.address);
    let expected_cancel = vec![
        &env,
        (
            client.address.clone(),
            (symbol_short!("sub_end"), sub1.clone()).into_val(&env),
            plan_id.into_val(&env),
        ),
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_capacity_updated"), plan_id).into_val(&env),
            (0u32, Some(2u32)).into_val(&env),
        ),
    ];
    assert_eq!(cancel_events, expected_cancel);

    // Unbounded plan (None) also emits sub_capacity_updated, with max_subscribers = None
    let unbounded_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&sub1, &unbounded_id);
    let unbounded_sub_events = env.events().all().filter_by_contract(&client.address);
    let expected_unbounded_sub = vec![
        &env,
        (
            client.address.clone(),
            (symbol_short!("sub_new"), sub1.clone()).into_val(&env),
            unbounded_id.into_val(&env),
        ),
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_capacity_updated"), unbounded_id).into_val(&env),
            (1u32, Option::<u32>::None).into_val(&env),
        ),
    ];
    assert_eq!(unbounded_sub_events, expected_unbounded_sub);

    client.cancel_subscription(&sub1, &unbounded_id);
    let unbounded_cancel_events = env.events().all().filter_by_contract(&client.address);
    let expected_unbounded_cancel = vec![
        &env,
        (
            client.address.clone(),
            (symbol_short!("sub_end"), sub1.clone()).into_val(&env),
            unbounded_id.into_val(&env),
        ),
        (
            client.address.clone(),
            (Symbol::new(&env, "sub_capacity_updated"), unbounded_id).into_val(&env),
            (0u32, Option::<u32>::None).into_val(&env),
        ),
    ];
    assert_eq!(unbounded_cancel_events, expected_unbounded_cancel);
}

#[test]
fn test_bounded_one_slot_repeated_cancel_resubscribe_cycles() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    token.mint(&sub1, &10_000);
    token.mint(&sub2, &10_000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(1));

    // Repeated subscribe -> full reject -> cancel -> resubscribe cycles at boundary max = 1
    for _ in 0..3 {
        client.subscribe(&sub1, &plan_id);
        assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
        assert_eq!(
            client.try_subscribe(&sub2, &plan_id),
            Err(Ok(Error::PlanCapacityReached))
        );

        client.cancel_subscription(&sub1, &plan_id);
        assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 0);

        // Alternate subscriber acquires freed slot, blocking original subscriber
        client.subscribe(&sub2, &plan_id);
        assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
        assert_eq!(
            client.try_subscribe(&sub1, &plan_id),
            Err(Ok(Error::PlanCapacityReached))
        );

        client.cancel_subscription(&sub2, &plan_id);
        assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 0);
    }

    // Original canceled subscriber can re-subscribe once the single slot is free
    client.subscribe(&sub1, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 1);
    assert_eq!(
        client.get_subscription(&sub1, &plan_id).unwrap().status,
        SubscriptionStatus::Active
    );
}

#[test]
fn test_unbounded_plan_tracks_active_subscribers() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    let sub3 = Address::generate(&env);
    token.mint(&sub1, &5000);
    token.mint(&sub2, &5000);
    token.mint(&sub3, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    client.subscribe(&sub1, &plan_id);
    client.subscribe(&sub2, &plan_id);
    client.subscribe(&sub3, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 3);

    client.cancel_subscription(&sub2, &plan_id);
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 2);
}

#[test]
fn test_bounded_plan_capacity_ceiling_rejects_at_bound() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();

    let sub2 = Address::generate(&env);
    token.mint(&sub1, &5000);
    token.mint(&sub2, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(u32::MAX));

    // Force the counter to the last free slot; the last subscriber must be accepted via `checked_add`
    // and the following one must be rejected by the `active >= max` bound check (no overflow).
    // Storage is forced because the public API cannot reach `u32::MAX - 1` in a unit test.
    let mut plan = client.get_plan(&plan_id).unwrap();
    plan.active_subscribers = u32::MAX - 1;
    env.as_contract(&client.address, || {
        crate::storage::set_plan(&env, plan_id, &plan);
    });

    client.subscribe(&sub1, &plan_id);
    assert_eq!(
        client.get_plan(&plan_id).unwrap().active_subscribers,
        u32::MAX
    );

    // At the ceiling the bound check rejects before `checked_add` can overflow
    assert_eq!(
        client.try_subscribe(&sub2, &plan_id),
        Err(Ok(Error::PlanCapacityReached))
    );
}

#[test]
fn test_unbounded_counter_overflow_returns_capacity_error() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();
    token.mint(&sub1, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &None);
    // With no bound to short-circuit, this is the only path that exercises the
    // `checked_add` overflow branch instead of the `active >= max` comparison.
    let mut plan = client.get_plan(&plan_id).unwrap();
    plan.active_subscribers = u32::MAX;
    env.as_contract(&client.address, || {
        crate::storage::set_plan(&env, plan_id, &plan);
    });

    // `checked_add` overflow on an unbounded plan is reported, never fatal
    assert_eq!(
        client.try_subscribe(&sub1, &plan_id),
        Err(Ok(Error::PlanCapacityReached))
    );
    assert_eq!(token.balance(&sub1), 5000);
    assert!(client.get_subscription(&sub1, &plan_id).is_none());
}

#[test]
fn test_counter_underflow_returns_typed_error_instead_of_trapping() {
    let env = Env::default();
    let (client, token, merchant, sub1, _, _) = setup(&env);
    client.initialize();
    token.mint(&sub1, &5000);

    let plan_id = client.create_plan(&merchant, &token.address, &1000, &2592000, &Some(2));
    client.subscribe(&sub1, &plan_id);

    // Simulate persisted counter drift: one live subscription, counter reads zero
    let mut plan = client.get_plan(&plan_id).unwrap();
    plan.active_subscribers = 0;
    env.as_contract(&client.address, || {
        crate::storage::set_plan(&env, plan_id, &plan);
    });

    assert_eq!(
        client.try_cancel_subscription(&sub1, &plan_id),
        Err(Ok(Error::CounterUnderflow))
    );
    // Read the event buffer before any other contract call replaces it
    assert_eq!(
        env.events()
            .all()
            .filter_by_contract(&client.address)
            .events()
            .len(),
        0,
        "failed cancellation must not emit sub_end or sub_capacity_updated"
    );
    // The failed cancellation changed neither the counter nor the subscription
    assert_eq!(client.get_plan(&plan_id).unwrap().active_subscribers, 0);
    assert_eq!(
        client.get_subscription(&sub1, &plan_id).unwrap().status,
        SubscriptionStatus::Active
    );
}
