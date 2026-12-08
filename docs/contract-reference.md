# SubPath Contract Reference

This document provides the technical reference for all entrypoints, storage structures, events, and error codes implemented in `subpath-core`.

## Public Entrypoints

### `initialize(env: Env) -> Result<(), Error>`
Initializes the contract storage and sets the initial plan counter to `1`.
* **Authorization**: None required. Callable once only.
* **Errors**: `AlreadyInitialized` if previously invoked.

### `create_plan(env: Env, merchant: Address, token: Address, amount: i128, cycle_seconds: u64, max_subscribers: Option<u32>) -> Result<u64, Error>`
Creates a new subscription plan with fixed billing cycle, payment terms, and optional subscriber capacity bound.
* **Authorization**: `merchant.require_auth()`
* **Parameters**:
  * `merchant`: Address receiving recurring payments.
  * `token`: Address of the SEP-41 token used for payment.
  * `amount`: Base units per billing cycle (must be > 0).
  * `cycle_seconds`: Interval in seconds between recurring payments (must be > 0).
  * `max_subscribers`: Optional maximum number of concurrent non-canceled subscriptions (`None` for unbounded up to the `u32::MAX` counter ceiling; `Some(0)` is rejected).
* **Returns**: Unique `plan_id: u64`.
* **Errors**: `NotInitialized`, `InvalidAmount`, `InvalidCycle`, `InvalidMaxSubscribers`.
* **Events Emitted**: `plan_add`

> **Storage schema change (hard cutover):** `Plan` gained the `max_subscribers` and `active_subscribers` fields. Plan entries persisted by a build that predates this change cannot be deserialized by this version, and no in-contract migration entrypoint is provided. Existing deployments must redeploy against a fresh plan namespace and subscribers must re-subscribe manually; the old plan IDs and subscription records are not carried over.

### `subscribe(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error>`
Registers a subscription to a specified plan, increments `plan.active_subscribers`, and pulls the initial cycle payment immediately.
* **Authorization**: `subscriber.require_auth()`
* **Parameters**:
  * `subscriber`: Address paying for the subscription.
  * `plan_id`: Identifier of the plan to subscribe to.
* **Errors**: `PlanNotFound`, `AlreadySubscribed`, `SubscriptionPaused`, `PlanCapacityReached` (also returned when the counter is already at `u32::MAX`), token transfer errors.
* **Events Emitted**: `sub_new`, `sub_capacity_updated`

### `pause_subscription(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error>`
Pauses an active subscription, preventing future billing executions. Paused subscriptions retain their occupied plan capacity slot so the subscriber can always resume without exceeding `max_subscribers`.
* **Authorization**: `subscriber.require_auth()`
* **Errors**: `SubscriptionNotFound`, `SubscriptionCanceled`.
* **Events Emitted**: `sub_pause`, `sub_capacity_updated` (count unchanged; the capacity event is skipped if the plan entry is missing, and pause still succeeds)

### `resume_subscription(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error>`
Resumes a paused subscription back to the `Active` state without changing occupied plan capacity.
* **Authorization**: `subscriber.require_auth()`
* **Errors**: `SubscriptionNotFound`, `SubscriptionCanceled`.
* **Events Emitted**: `sub_resume`, `sub_capacity_updated` (count unchanged; the capacity event is skipped if the plan entry is missing, and resume still succeeds)

### `cancel_subscription(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error>`
Permanently cancels an active or paused subscription and frees its capacity slot on the plan. Cancelling an already-canceled subscription is idempotent: it returns `Ok(())` without decrementing the counter or emitting events. That short-circuit runs before the plan load, so an already-canceled subscription on a missing plan still returns `Ok(())`.
* **Authorization**: `subscriber.require_auth()`
* **Errors**: `SubscriptionNotFound`, `PlanNotFound`, `CounterUnderflow` (persisted counter drift; no state is written).
* **Events Emitted**: `sub_end`, `sub_capacity_updated`

### `execute_billing(env: Env, subscriber: Address, plan_id: u64) -> Result<(), Error>`
Executes recurring payment collection for an active subscription once the due time has passed.
* **Authorization**: **Permissionless** (no caller authentication required).
* **Parameters**:
  * `subscriber`: Address of the subscriber.
  * `plan_id`: Identifier of the plan.
* **Errors**: `SubscriptionNotFound`, `SubscriptionCanceled`, `SubscriptionPaused`, `BillingTooEarly`, `PlanNotFound`, token allowance errors.
* **Events Emitted**: `sub_billed`

### Read-Only Helper Functions

* `get_plan(env: Env, plan_id: u64) -> Option<Plan>`: Returns plan details or None.
* `get_subscription(env: Env, subscriber: Address, plan_id: u64) -> Option<Subscription>`: Returns subscription state or None.
* `next_plan_id(env: Env) -> u64`: Returns current value of the plan sequence counter.

---

## Events Reference

All events use standard Soroban event structures:

| Event Name | Topics | Data | Description |
| :--- | :--- | :--- | :--- |
| `plan_add` | `["plan_add", merchant: Address]` | `plan_id: u64` | Emitted when a merchant creates a new plan. |
| `sub_new` | `["sub_new", subscriber: Address]` | `plan_id: u64` | Emitted when a user initiates a subscription. |
| `sub_pause` | `["sub_pause", subscriber: Address]` | `plan_id: u64` | Emitted when a subscription is paused. |
| `sub_resume` | `["sub_resume", subscriber: Address]` | `plan_id: u64` | Emitted when a subscription is resumed. |
| `sub_end` | `["sub_end", subscriber: Address]` | `plan_id: u64` | Emitted when a subscription is canceled. |
| `sub_billed` | `["sub_billed", subscriber: Address]` | `plan_id: u64` | Emitted upon successful recurring billing. |
| `sub_capacity_updated` | `["sub_capacity_updated", plan_id: u64]` | `(active_subscribers: u32, max_subscribers: Option<u32>)` | Emitted on subscribe, pause, resume, and cancellation for bounded and unbounded plans. Pause/resume report an unchanged count (and skip the event if the plan entry is missing); unbounded plans report `max_subscribers = None`. |

---

## Error Codes

| Code | Error Variant | Description |
| :--- | :--- | :--- |
| `1` | `NotAuthorized` | Caller is not authorized for this operation. |
| `2` | `AlreadyInitialized` | Protocol initialize was already executed. |
| `3` | `PlanNotFound` | Specified plan_id does not exist in storage. |
| `4` | `SubscriptionNotFound` | No subscription record exists for this pair. |
| `5` | `SubscriptionCanceled` | Subscription is permanently canceled. |
| `6` | `BillingTooEarly` | Current ledger timestamp is before next_billing_time. |
| `7` | `InvalidAmount` | Plan amount must be greater than zero. |
| `8` | `InvalidCycle` | Billing cycle seconds must be greater than zero. |
| `9` | `AlreadySubscribed` | User is already actively subscribed to this plan. |
| `10` | `SubscriptionPaused` | Cannot execute billing while subscription is paused. |
| `11` | `NotInitialized` | Protocol has not been initialized. |
| `12` | `PlanCapacityReached` | Plan has reached its configured `max_subscribers` capacity bound, or the counter is at `u32::MAX`. |
| `13` | `InvalidMaxSubscribers` | Configured `max_subscribers` bound must be greater than zero when specified. |
| `14` | `CounterUnderflow` | Persisted `active_subscribers` is zero while a live subscription is being canceled. Indicates corrupted storage state, not a normal user rejection. |
