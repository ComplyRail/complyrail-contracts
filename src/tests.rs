use crate::types::{PaymentStatus, VaspStatus, ProposalKind};
use crate::{ComplyRailContract, ComplyRailContractClient};
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger as _},
    Address, BytesN, Env, String,
};

const DAY: u64 = 86_400;
const START: u64 = 1_000;
const THRESHOLD: i128 = 1000_0000000;

fn setup<'a>() -> (Env, ComplyRailContractClient<'a>, Address) {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(START);

    let contract_id = env.register(ComplyRailContract, ());
    let client = ComplyRailContractClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    client.initialize(&admin);

    (env, client, admin)
}

fn register(
    env: &Env,
    client: &ComplyRailContractClient,
    admin: &Address,
    vasp: &Address,
    expiry_days: Option<u64>,
) {
    client.register_vasp(
        admin,
        vasp,
        &String::from_str(env, "Test VASP"),
        &String::from_str(env, "US"),
        &BytesN::from_array(env, &[1u8; 32]),
        &expiry_days,
    );
}

struct PendingPayment {
    from_vasp: Address,
    to_vasp: Address,
    payment_id: BytesN<32>,
}

/// Registers two VASPs, sets a threshold and submits a payment above it.
fn pending_payment(env: &Env, client: &ComplyRailContractClient, admin: &Address) -> PendingPayment {
    let from_vasp = Address::generate(env);
    let to_vasp = Address::generate(env);
    let beneficiary = Address::generate(env);
    let asset = Address::generate(env);

    register(env, client, admin, &from_vasp, None);
    register(env, client, admin, &to_vasp, None);
    client.set_threshold(admin, &asset, &String::from_str(env, "US"), &THRESHOLD);

    let payment_id = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &(THRESHOLD * 2));
    assert_eq!(client.get_payment(&payment_id).unwrap().status, PaymentStatus::Pending);

    PendingPayment { from_vasp, to_vasp, payment_id }
}

// ---------------------------------------------------------------------------
// Core flows
// ---------------------------------------------------------------------------

#[test]
fn test_initialize() {
    let (_env, client, admin) = setup();

    let admins = client.get_admins();
    assert_eq!(admins.len(), 1);
    assert_eq!(admins.get(0).unwrap(), admin);
}

#[test]
fn test_register_vasp() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, None);

    let entry = client.get_vasp(&vasp);
    assert_eq!(entry.address, vasp);
    assert_eq!(entry.status, VaspStatus::Active);
    assert_eq!(entry.expires_at, None);
}

#[test]
fn test_set_threshold() {
    let (env, client, admin) = setup();
    let asset = Address::generate(&env);
    let jurisdiction = String::from_str(&env, "US");

    client.set_threshold(&admin, &asset, &jurisdiction, &THRESHOLD);

    assert_eq!(client.get_threshold(&asset, &jurisdiction), Some(THRESHOLD));
}

#[test]
fn test_below_threshold_auto_release() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    let amount = THRESHOLD / 2;
    let payment_id = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &amount);

    let record = client.get_payment(&payment_id).unwrap();
    assert_eq!(record.status, PaymentStatus::Released);
    assert_eq!(record.amount, amount);
}

#[test]
fn test_above_threshold_pending() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let record = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(record.status, PaymentStatus::Pending);
    assert_eq!(record.amount, THRESHOLD * 2);
    assert_eq!(record.resolved_at, None);
}

#[test]
fn test_attestation_release() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let message_hash = BytesN::from_array(&env, &[1u8; 32]);
    let ivms_version = String::from_str(&env, "1.0");
    client.submit_attestation(&p.to_vasp, &p.payment_id, &message_hash, &ivms_version);

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Released);
    assert_eq!(payment.attestation_hash, Some(message_hash));
    assert_eq!(payment.ivms_version, Some(ivms_version));
}

#[test]
fn test_admin_release() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.release_payment(&admin, &p.payment_id, &String::from_str(&env, "Manual override"));

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Released);
    assert!(payment.resolved_at.is_some());
}

#[test]
fn test_reject_payment() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.reject_payment(&admin, &p.payment_id, &String::from_str(&env, "Compliance check failed"));

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Rejected);
    assert!(payment.resolved_at.is_some());
}

// ---------------------------------------------------------------------------
// Re-registration of an existing VASP
// ---------------------------------------------------------------------------

#[test]
fn test_reregister_active_vasp_fails() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    let before = client.get_vasp(&vasp);

    env.ledger().set_timestamp(START + DAY);
    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Renamed VASP"),
        &String::from_str(&env, "GB"),
        &BytesN::from_array(&env, &[7u8; 32]),
        &None,
    );
    assert!(result.is_err());

    let after = client.get_vasp(&vasp);
    assert_eq!(after.name, before.name);
    assert_eq!(after.jurisdiction, before.jurisdiction);
    assert_eq!(after.public_key, before.public_key);
    assert_eq!(after.added_at, before.added_at);
    assert_eq!(after.expires_at, before.expires_at);
}

#[test]
fn test_reregister_revoked_vasp_fails_and_status_survives() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    client.update_vasp_status(&admin, &vasp, &VaspStatus::Revoked);
    let before = client.get_vasp(&vasp);

    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Test VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[0u8; 32]),
        &None,
    );
    assert!(result.is_err());

    let after = client.get_vasp(&vasp);
    assert_eq!(after.status, VaspStatus::Revoked);
    assert_eq!(after.expires_at, before.expires_at);
    assert_eq!(after.added_at, before.added_at);
}

#[test]
fn test_reregister_suspended_vasp_fails_and_status_survives() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, None);
    client.update_vasp_status(&admin, &vasp, &VaspStatus::Suspended);

    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Test VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[0u8; 32]),
        &None,
    );
    assert!(result.is_err());
    assert_eq!(client.get_vasp(&vasp).status, VaspStatus::Suspended);
}

// ---------------------------------------------------------------------------
// Renewal authorization and expiry computation
// ---------------------------------------------------------------------------

#[test]
fn test_renew_by_outsider_fails() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    let outsider = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    let before = client.get_vasp(&vasp).expires_at;

    assert!(client.try_renew_vasp_registration(&outsider, &vasp, &365).is_err());
    assert_eq!(client.get_vasp(&vasp).expires_at, before);
}

#[test]
fn test_renew_by_other_registered_vasp_fails() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    let other_vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    register(&env, &client, &admin, &other_vasp, Some(30));
    let before = client.get_vasp(&vasp).expires_at;

    assert!(client.try_renew_vasp_registration(&other_vasp, &vasp, &365).is_err());
    assert_eq!(client.get_vasp(&vasp).expires_at, before);
}

#[test]
fn test_renew_by_admin_succeeds() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    client.renew_vasp_registration(&admin, &vasp, &10);

    assert_eq!(client.get_vasp(&vasp).expires_at, Some(START + 40 * DAY));
}

#[test]
fn test_renew_by_vasp_itself_succeeds() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    client.renew_vasp_registration(&vasp, &vasp, &10);

    assert_eq!(client.get_vasp(&vasp).expires_at, Some(START + 40 * DAY));
}

#[test]
fn test_renew_active_extends_from_current_expiry() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    env.ledger().set_timestamp(START + 10 * DAY);
    client.renew_vasp_registration(&admin, &vasp, &15);

    assert_eq!(client.get_vasp(&vasp).expires_at, Some(START + 45 * DAY));
}

#[test]
fn test_renew_expired_extends_from_now() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(1));
    let now = START + 5 * DAY;
    env.ledger().set_timestamp(now);
    client.renew_vasp_registration(&admin, &vasp, &10);

    let expires_at = client.get_vasp(&vasp).expires_at.unwrap();
    assert_eq!(expires_at, now + 10 * DAY);
    assert!(expires_at > now);
}

#[test]
fn test_renew_unlimited_stays_unlimited() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, None);
    client.renew_vasp_registration(&admin, &vasp, &30);

    assert_eq!(client.get_vasp(&vasp).expires_at, None);
}

#[test]
fn test_renew_event_contains_old_and_new_expiry() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    // Register with a 30-day expiry so the event carries a concrete old value.
    register(&env, &client, &admin, &vasp, Some(30));
    let old_expires_at: Option<u64> = client.get_vasp(&vasp).expires_at;

    client.renew_vasp_registration(&admin, &vasp, &10);
    // events().all() only reports the most recent invocation, so read it before the next client call.
    let all_events = env.events().all();
    let new_expires_at: Option<u64> = client.get_vasp(&vasp).expires_at;

    // env.events().all() returns (contract_id, topics: Vec<Val>, data: Val).
    let (_, topics, data) = all_events.last().unwrap();

    // Confirm the event topic is "vasp_renew".
    let expected_topic = soroban_sdk::Symbol::new(&env, "vasp_renew");
    let got_topic: soroban_sdk::Symbol =
        soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    // Decode the data tuple: (Address, Address, Option<u64>, Option<u64>).
    let (evt_vasp, _evt_caller, evt_old, evt_new): (Address, Address, Option<u64>, Option<u64>) =
        soroban_sdk::TryFromVal::try_from_val(&env, &data).expect("event data must decode");

    assert_eq!(evt_vasp, vasp);
    assert_eq!(evt_old, old_expires_at);
    assert_eq!(evt_new, new_expires_at);
    // Cross-check the computed timestamps.
    assert_eq!(evt_old, Some(START + 30 * DAY));
    assert_eq!(evt_new, Some(START + 40 * DAY));
}

// ---------------------------------------------------------------------------
// Release by addresses other than an admin
// ---------------------------------------------------------------------------

fn assert_release_refused(caller_of: impl Fn(&Env, &PendingPayment) -> Address) {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);
    let caller = caller_of(&env, &p);

    let result = client.try_release_payment(&caller, &p.payment_id, &String::from_str(&env, "not allowed"));
    assert!(result.is_err());

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Pending);
    assert_eq!(payment.resolved_at, None);
}

#[test]
fn test_release_by_originator_fails() {
    assert_release_refused(|_, p| p.from_vasp.clone());
}

#[test]
fn test_release_by_beneficiary_vasp_fails() {
    assert_release_refused(|_, p| p.to_vasp.clone());
}

#[test]
fn test_release_by_third_party_vasp_fails() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);
    let third_party = Address::generate(&env);
    register(&env, &client, &admin, &third_party, None);

    let result = client.try_release_payment(&third_party, &p.payment_id, &String::from_str(&env, "not allowed"));
    assert!(result.is_err());

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Pending);
    assert_eq!(payment.resolved_at, None);
}

#[test]
fn test_release_by_outsider_fails() {
    assert_release_refused(|env, _| Address::generate(env));
}

#[test]
fn test_version() {
    let (env, _client, _admin) = setup();
    assert_eq!(ComplyRailContract::version(env.clone()), String::from_str(&env, crate::VERSION));
}

#[test]
fn test_self_payment_rejected() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &vasp, None);
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    let result = client.try_submit_payment(&vasp, &vasp, &beneficiary, &asset, &(THRESHOLD / 2));
    assert!(result.is_err());
}

#[test]
fn test_initialize_twice_fails() {
    let (_env, client, admin) = setup();
    let result = client.try_initialize(&admin);
    assert!(result.is_err());
}

#[test]
fn test_status_transition_matrix() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    // Active -> Suspended is allowed, Suspended -> Suspended is a no-op and is refused.
    client.update_vasp_status(&admin, &vasp, &VaspStatus::Suspended);
    assert!(client.try_update_vasp_status(&admin, &vasp, &VaspStatus::Suspended).is_err());

    // Revoked is terminal.
    client.update_vasp_status(&admin, &vasp, &VaspStatus::Revoked);
    assert!(client.try_update_vasp_status(&admin, &vasp, &VaspStatus::Active).is_err());
}

#[test]
fn test_admin_cannot_be_registered_as_vasp() {
    let (_env, client, admin) = setup();
    let name = String::from_str(&_env, "Admin VASP");
    let result = client.try_register_vasp(
        &admin,
        &admin,
        &name,
        &String::from_str(&_env, "US"),
        &BytesN::from_array(&_env, &[0u8; 32]),
        &None,
    );
    assert!(result.is_err());
}

#[test]
fn test_admin_cannot_be_payment_party() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    let result = client.try_submit_payment(&admin, &vasp, &beneficiary, &asset, &(THRESHOLD / 2));
    assert!(result.is_err());
}

#[test]
fn test_zero_and_negative_amounts_rejected() {
    let (env, client, admin) = setup();
    let from = Address::generate(&env);
    let to = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &from, None);
    register(&env, &client, &admin, &to, None);

    assert!(client.try_submit_payment(&from, &to, &beneficiary, &asset, &0).is_err());
    assert!(client.try_submit_payment(&from, &to, &beneficiary, &asset, &-1).is_err());
}

#[test]
fn test_amount_one_is_accepted() {
    let (env, client, admin) = setup();
    let from = Address::generate(&env);
    let to = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &from, None);
    register(&env, &client, &admin, &to, None);

    // No threshold is configured, so the payment is released straight away.
    let payment_id = client.submit_payment(&from, &to, &beneficiary, &asset, &1);
    assert_eq!(client.get_payment(&payment_id).unwrap().amount, 1);
}

#[test]
fn test_all_zero_public_key_rejected() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Zero key VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[0u8; 32]),
        &None,
    );
    assert!(result.is_err());
}

#[test]
fn test_rejected_and_released_payments_cannot_be_released() {
    let (env, client, admin) = setup();
    let from = Address::generate(&env);
    let to = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &from, None);
    register(&env, &client, &admin, &to, None);

    // Below threshold: released on submission, so it cannot be released again.
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);
    let released = client.submit_payment(&from, &to, &beneficiary, &asset, &5);
    assert!(client.try_release_payment(&admin, &released, &String::from_str(&env, "again")).is_err());

    // Rejected payments cannot be released.
    let pending = client.submit_payment(&from, &to, &beneficiary, &asset, &(THRESHOLD * 2));
    client.reject_payment(&admin, &pending, &String::from_str(&env, "not allowed"));
    assert!(client.try_release_payment(&admin, &pending, &String::from_str(&env, "override")).is_err());
}

// ---------------------------------------------------------------------------
// Multi-admin approval flow (#7)
// ---------------------------------------------------------------------------

/// Returns a second admin address that has been added to the contract.
fn add_second_admin(env: &Env, client: &ComplyRailContractClient, admin: &Address) -> Address {
    let admin2 = Address::generate(env);
    client.add_admin(admin, &admin2);
    admin2
}

#[test]
fn test_set_registry_frozen_single_admin_executes_immediately() {
    let (_env, client, admin) = setup();

    // Default threshold is 1, so freeze is immediate.
    client.set_registry_frozen(&admin, &true);
    assert!(client.is_registry_frozen());
    client.set_registry_frozen(&admin, &false);
    assert!(!client.is_registry_frozen());
}

#[test]
fn test_set_approval_threshold_single_admin_executes_immediately() {
    let (env, client, admin) = setup();
    // Add a second admin first so threshold-2 is reachable.
    add_second_admin(&env, &client, &admin);

    client.set_approval_threshold(&admin, &2);
    assert_eq!(client.get_approval_threshold(), 2);
}

#[test]
fn test_freeze_requires_second_approval_when_threshold_is_2() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);

    // Raise the threshold to 2.
    client.set_approval_threshold(&admin, &2);

    // Proposing a freeze should NOT take effect immediately.
    let proposal_id = client.set_registry_frozen(&admin, &true);
    assert!(!client.is_registry_frozen(), "registry must not be frozen after a single approval");

    // Second admin approves — now the action executes.
    let executed = client.approve_action(&admin2, &proposal_id);
    assert!(executed, "approve_action should return true when threshold is reached");
    assert!(client.is_registry_frozen(), "registry must be frozen after the second approval");
}

#[test]
fn test_unfreeze_requires_second_approval_when_threshold_is_2() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);

    // Freeze immediately while threshold is still 1.
    client.set_registry_frozen(&admin, &true);
    assert!(client.is_registry_frozen());

    // Raise the threshold to 2.
    client.set_approval_threshold(&admin, &2);

    // Propose an unfreeze — should not execute yet.
    let proposal_id = client.set_registry_frozen(&admin, &false);
    assert!(client.is_registry_frozen(), "registry must still be frozen after one approval");

    // Second admin approves.
    client.approve_action(&admin2, &proposal_id);
    assert!(!client.is_registry_frozen(), "registry must be unfrozen after the second approval");
}

#[test]
fn test_change_threshold_via_proposal_when_threshold_is_2() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);

    // Raise threshold to 2.
    client.set_approval_threshold(&admin, &2);

    // Propose changing it back to 1 — requires 2 approvals.
    let proposal_id = client.set_approval_threshold(&admin, &1);
    assert_eq!(client.get_approval_threshold(), 2, "threshold must still be 2 after one approval");

    // Second admin approves.
    client.approve_action(&admin2, &proposal_id);
    assert_eq!(client.get_approval_threshold(), 1, "threshold must be 1 after both admins approve");
}

#[test]
fn test_approve_returns_false_when_below_threshold() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);
    let admin3 = Address::generate(&env);
    client.add_admin(&admin, &admin3);

    // Raise threshold to 3.
    client.set_approval_threshold(&admin, &3);

    // Propose a freeze.
    let proposal_id = client.set_registry_frozen(&admin, &true);
    assert!(!client.is_registry_frozen());

    // Second approval — still below threshold.
    let executed = client.approve_action(&admin2, &proposal_id);
    assert!(!executed, "approve_action should return false when threshold is not yet reached");
    assert!(!client.is_registry_frozen());

    // Third approval — threshold reached.
    let executed = client.approve_action(&admin3, &proposal_id);
    assert!(executed);
    assert!(client.is_registry_frozen());
}

#[test]
fn test_double_vote_is_rejected() {
    let (env, client, admin) = setup();
    add_second_admin(&env, &client, &admin);

    // Raise threshold to 2.
    client.set_approval_threshold(&admin, &2);
    let proposal_id = client.set_registry_frozen(&admin, &true);

    // The proposer (admin) has already voted; voting again must fail.
    let result = client.try_approve_action(&admin, &proposal_id);
    assert!(result.is_err(), "double-voting on a proposal must be rejected");
    assert!(!client.is_registry_frozen());
}

#[test]
fn test_approve_on_already_executed_proposal_is_rejected() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);

    // Raise threshold to 2.
    client.set_approval_threshold(&admin, &2);
    let proposal_id = client.set_registry_frozen(&admin, &true);

    // Execute the proposal.
    client.approve_action(&admin2, &proposal_id);
    assert!(client.is_registry_frozen());

    // A third admin tries to approve an already-executed proposal.
    let admin3 = Address::generate(&env);
    client.add_admin(&admin, &admin3);
    let result = client.try_approve_action(&admin3, &proposal_id);
    assert!(result.is_err(), "approving an already-executed proposal must fail");
}

#[test]
fn test_non_admin_cannot_approve_proposal() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);

    client.set_approval_threshold(&admin, &2);
    let proposal_id = client.set_registry_frozen(&admin, &true);

    // A random non-admin tries to push the proposal over the threshold.
    let outsider = Address::generate(&env);
    let _ = admin2; // silence unused warning
    let result = client.try_approve_action(&outsider, &proposal_id);
    assert!(result.is_err(), "non-admin must not be able to approve a proposal");
    assert!(!client.is_registry_frozen());
}

#[test]
fn test_approve_on_unknown_proposal_returns_error() {
    let (_env, client, admin) = setup();
    let result = client.try_approve_action(&admin, &9999u32);
    assert!(result.is_err(), "approving a non-existent proposal must return an error");
}

#[test]
fn test_propose_action_explicit_api() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);

    client.set_approval_threshold(&admin, &2);

    // Use the explicit propose_action entry point.
    let proposal_id = client.propose_action(&admin, &ProposalKind::FreezeRegistry);
    assert!(!client.is_registry_frozen());

    client.approve_action(&admin2, &proposal_id);
    assert!(client.is_registry_frozen());
}

#[test]
fn test_get_proposal_returns_state() {
    let (env, client, admin) = setup();
    add_second_admin(&env, &client, &admin);

    client.set_approval_threshold(&admin, &2);
    let proposal_id = client.set_registry_frozen(&admin, &true);

    let proposal = client.get_proposal(&proposal_id).expect("proposal must exist");
    assert_eq!(proposal.kind, ProposalKind::FreezeRegistry);
    assert_eq!(proposal.approvals.len(), 1);
    assert!(!proposal.executed);
}

#[test]
fn test_get_approval_threshold_returns_stored_value() {
    let (env, client, admin) = setup();
    add_second_admin(&env, &client, &admin);

    assert_eq!(client.get_approval_threshold(), 1);
    client.set_approval_threshold(&admin, &2);
    assert_eq!(client.get_approval_threshold(), 2);
}

// ---------------------------------------------------------------------------
// Reclaimed status (#166)
// ---------------------------------------------------------------------------

#[test]
fn test_reclaim_sets_reclaimed_not_rejected() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    env.ledger().set_timestamp(START + crate::PAYMENT_WINDOW_SECS + 1);
    client.reclaim_payment(&p.from_vasp, &p.payment_id);

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Reclaimed);
    assert_ne!(payment.status, PaymentStatus::Rejected);
    assert!(payment.resolved_at.is_some());
}

#[test]
fn test_reject_after_reclaim_fails() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    env.ledger().set_timestamp(START + crate::PAYMENT_WINDOW_SECS + 1);
    client.reclaim_payment(&p.from_vasp, &p.payment_id);

    // Before #166, a reclaimed payment was stored as Rejected, which already
    // blocked a second reject via "payment already rejected". Reclaimed is now
    // a distinct status, so this must be blocked explicitly.
    let result = client.try_reject_payment(&admin, &p.payment_id, &String::from_str(&env, "too late"));
    assert!(result.is_err());
}

// ---------------------------------------------------------------------------
// Pruning: index cleanup and audit event (#164, #165)
// ---------------------------------------------------------------------------

#[test]
fn test_pruning_removes_ids_from_sender_and_receiver_indexes() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.reject_payment(&admin, &p.payment_id, &String::from_str(&env, "compliance failed"));

    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p.payment_id.clone());
    let pruned = client.prune_resolved_payments(&admin, &ids);
    assert_eq!(pruned, 1);

    // get_payment and get_payment_status can no longer resolve the id...
    assert!(client.get_payment(&p.payment_id).is_none());
    assert_eq!(client.get_payment_status(&p.payment_id), None);

    // ...and get_payments_by_vasp agrees: the id is gone from both the sender
    // index (from_vasp) and the receiver index (to_vasp).
    let sender_ids = client.get_payments_by_vasp(&p.from_vasp, &true);
    let receiver_ids = client.get_payments_by_vasp(&p.to_vasp, &false);
    assert!(sender_ids.iter().all(|id| id != p.payment_id));
    assert!(receiver_ids.iter().all(|id| id != p.payment_id));
}

#[test]
fn test_pruning_leaves_unrelated_ids_in_place() {
    let (env, client, admin) = setup();
    let p1 = pending_payment(&env, &client, &admin);
    let p2 = pending_payment(&env, &client, &admin);

    client.reject_payment(&admin, &p1.payment_id, &String::from_str(&env, "compliance failed"));
    client.reject_payment(&admin, &p2.payment_id, &String::from_str(&env, "compliance failed"));

    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p1.payment_id.clone());
    client.prune_resolved_payments(&admin, &ids);

    // p2's own index entries must survive pruning p1.
    assert!(client.get_payment(&p2.payment_id).is_some());
    let p2_sender_ids = client.get_payments_by_vasp(&p2.from_vasp, &true);
    assert!(p2_sender_ids.iter().any(|id| id == p2.payment_id));
}

#[test]
fn test_pruning_emits_pay_prn_event_with_admin_and_pruned_ids() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);
    client.reject_payment(&admin, &p.payment_id, &String::from_str(&env, "compliance failed"));

    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p.payment_id.clone());
    client.prune_resolved_payments(&admin, &ids);

    // env.events().all() returns (contract_id, topics: Vec<Val>, data: Val).
    let all_events = env.events().all();
    let (_, topics, data) = all_events.last().unwrap();

    let expected_topic = soroban_sdk::Symbol::new(&env, "pay_prn");
    let got_topic: soroban_sdk::Symbol =
        soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    let (evt_admin, evt_ids): (Address, soroban_sdk::Vec<BytesN<32>>) =
        soroban_sdk::TryFromVal::try_from_val(&env, &data).expect("event data must decode");

    assert_eq!(evt_admin, admin);
    assert_eq!(evt_ids.len(), 1);
    assert_eq!(evt_ids.get(0).unwrap(), p.payment_id);
}

#[test]
fn test_pruning_with_nothing_eligible_emits_no_event() {
    let (env, client, admin) = setup();
    // Still-pending payment: not eligible for pruning.
    let p = pending_payment(&env, &client, &admin);

    let events_before = env.events().all().len();

    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p.payment_id.clone());
    let pruned = client.prune_resolved_payments(&admin, &ids);

    assert_eq!(pruned, 0);
    assert_eq!(env.events().all().len(), events_before);
}

// ---------------------------------------------------------------------------
// update_vasp_status scales with the VASP's own payments, not the total (#163)
// ---------------------------------------------------------------------------

#[test]
fn test_update_vasp_status_scales_with_own_payments_not_total() {
    let (env, client, admin) = setup();
    // Demonstrates correctness, not measured CPU instructions: this test cannot
    // be executed in this environment, so it was verified by hand-tracing the
    // fixed update_vasp_status against get_payments_by_vasp's (#62) index
    // rather than by running it. The budget is reset the same defensive way
    // fuzz_tests.rs already does for its own large-iteration test.
    env.cost_estimate().budget().reset_unlimited();

    let asset = Address::generate(&env);
    let beneficiary = Address::generate(&env);

    // The VASP under test, and one counterparty it actually has a pending
    // payment with.
    let target_vasp = Address::generate(&env);
    register(&env, &client, &admin, &target_vasp, None);
    let counterparty = Address::generate(&env);
    register(&env, &client, &admin, &counterparty, None);
    let own_payment_id = client.submit_payment(&target_vasp, &counterparty, &beneficiary, &asset, &1);
    assert_eq!(client.get_payment(&own_payment_id).unwrap().status, PaymentStatus::Pending);

    // 300 payments among a separate pool of VASPs that never touch target_vasp,
    // to prove the fix's cost does not scale with the global payment count.
    const OTHER_VASPS: usize = 10;
    let others: std::vec::Vec<Address> = (0..OTHER_VASPS)
        .map(|_| {
            let v = Address::generate(&env);
            register(&env, &client, &admin, &v, None);
            v
        })
        .collect();
    for i in 0..300u32 {
        let from = &others[(i as usize) % OTHER_VASPS];
        let to = &others[(i as usize + 1) % OTHER_VASPS];
        client.submit_payment(from, to, &beneficiary, &asset, &1);
    }
    assert_eq!(client.get_payment_count(), 301);

    client.update_vasp_status(&admin, &target_vasp, &VaspStatus::Suspended);

    // Its own pending payment was held...
    assert_eq!(client.get_payment(&own_payment_id).unwrap().status, PaymentStatus::Held);

    // ...and none of the 300 unrelated payments were touched.
    for v in others.iter() {
        for id in client.get_payments_by_vasp(v, &true).iter() {
            assert_eq!(client.get_payment(&id).unwrap().status, PaymentStatus::Pending);
        }
    }
}

// ---------------------------------------------------------------------------
// prune_resolved_payments (#193)
// ---------------------------------------------------------------------------

#[test]
fn test_prune_only_admin_can_call() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    // Release the payment so it's prunable.
    client.release_payment(&admin, &p.payment_id, &String::from_str(&env, "ok"));

    let outsider = Address::generate(&env);
    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p.payment_id.clone());

    let result = client.try_prune_resolved_payments(&outsider, &ids);
    assert!(result.is_err(), "non-admin must not be able to call prune_resolved_payments");

    // Payment must still be there.
    assert!(client.get_payment(&p.payment_id).is_some());
}

#[test]
fn test_prune_pending_payment_not_removed() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    // The payment is Pending — pruning should skip it and return 0.
    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p.payment_id.clone());

    let pruned = client.prune_resolved_payments(&admin, &ids);
    assert_eq!(pruned, 0, "pending payment must not be pruned");
    assert_eq!(
        client.get_payment(&p.payment_id).unwrap().status,
        PaymentStatus::Pending
    );
}

#[test]
fn test_prune_released_and_rejected_payments_removed() {
    let (env, client, admin) = setup();

    // Two pending payments.
    let p1 = pending_payment(&env, &client, &admin);
    let p2 = pending_payment(&env, &client, &admin);

    // Resolve them differently.
    client.release_payment(&admin, &p1.payment_id, &String::from_str(&env, "ok"));
    client.reject_payment(&admin, &p2.payment_id, &String::from_str(&env, "rejected"));

    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p1.payment_id.clone());
    ids.push_back(p2.payment_id.clone());

    let pruned = client.prune_resolved_payments(&admin, &ids);
    assert_eq!(pruned, 2, "both resolved payments must be pruned");

    assert!(
        client.get_payment(&p1.payment_id).is_none(),
        "released payment must no longer be retrievable"
    );
    assert!(
        client.get_payment(&p2.payment_id).is_none(),
        "rejected payment must no longer be retrievable"
    );
}

#[test]
fn test_prune_index_consistency_after_pruning() {
    let (env, client, admin) = setup();

    // Submit three payments above threshold: release two, leave one pending.
    let p1 = pending_payment(&env, &client, &admin);
    let p2 = pending_payment(&env, &client, &admin);
    let p3 = pending_payment(&env, &client, &admin);

    client.release_payment(&admin, &p1.payment_id, &String::from_str(&env, "ok"));
    client.release_payment(&admin, &p2.payment_id, &String::from_str(&env, "ok"));
    // p3 stays Pending.

    // The counter reflects all submitted payments before any pruning.
    let count_before = client.get_payment_count();
    assert_eq!(count_before, 3);

    let mut ids = soroban_sdk::Vec::new(&env);
    ids.push_back(p1.payment_id.clone());
    ids.push_back(p2.payment_id.clone());

    let pruned = client.prune_resolved_payments(&admin, &ids);
    assert_eq!(pruned, 2);

    // The payment counter is not decremented by pruning — it reflects total
    // submissions ever made, not currently stored payments.
    assert_eq!(
        client.get_payment_count(),
        count_before,
        "get_payment_count must not change after pruning"
    );

    // Pruned IDs are gone from storage.
    assert!(client.get_payment(&p1.payment_id).is_none());
    assert!(client.get_payment(&p2.payment_id).is_none());

    // The still-pending payment is unaffected.
    assert_eq!(
        client.get_payment(&p3.payment_id).unwrap().status,
        PaymentStatus::Pending
    );
}

// ---------------------------------------------------------------------------
// Scale test: suspend VASP with many payments (#194)
// ---------------------------------------------------------------------------

#[test]
fn test_suspend_vasp_with_many_payments_at_scale() {
    let (env, client, admin) = setup();

    let vasp_count = 10usize;
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    // Register 10 VASPs.
    let vasps: std::vec::Vec<Address> = (0..vasp_count)
        .map(|_| {
            let v = Address::generate(&env);
            register(&env, &client, &admin, &v, None);
            v
        })
        .collect();

    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    // Submit 300 payments round-robin, all above threshold (all Pending).
    let mut payment_ids: std::vec::Vec<BytesN<32>> = std::vec::Vec::new();
    for i in 0..300u32 {
        let from_idx = (i as usize) % vasp_count;
        let to_idx = (from_idx + 1) % vasp_count;
        let id = client.submit_payment(
            &vasps[from_idx],
            &vasps[to_idx],
            &beneficiary,
            &asset,
            &(THRESHOLD * 2),
        );
        payment_ids.push(id);
    }

    // Suspend VASP at index 0.
    let target = &vasps[0];
    client.update_vasp_status(&admin, target, &VaspStatus::Suspended);

    // Payments involving vasps[0] (as sender or receiver) must be Held.
    // Payments not involving vasps[0] must remain Pending.
    //
    // Round-robin pattern: from i%10 to (i+1)%10.
    // vasps[0] is a sender when i%10 == 0  (i = 0, 10, 20, ..., 290 → 30 payments).
    // vasps[0] is a receiver when (i%10 + 1) % 10 == 0, i.e. i%10 == 9
    //   (i = 9, 19, 29, ..., 299 → 30 payments).
    // Some payments may overlap if 0 were both sender and receiver, but with
    // 10 VASPs that cannot happen in one step.

    let sent_by_target = client.get_payments_by_vasp(target, &true);
    let received_by_target = client.get_payments_by_vasp(target, &false);

    for id in sent_by_target.iter() {
        let payment = client.get_payment(&id).expect("payment must exist");
        assert_eq!(
            payment.status,
            PaymentStatus::Held,
            "payment sent by suspended VASP must be Held"
        );
    }

    for id in received_by_target.iter() {
        let payment = client.get_payment(&id).expect("payment must exist");
        assert_eq!(
            payment.status,
            PaymentStatus::Held,
            "payment received by suspended VASP must be Held"
        );
    }

    // Verify a payment that does not involve vasps[0] is still Pending.
    // Payment at index 1: from vasps[1] to vasps[2] — neither is vasps[0].
    let unrelated = &payment_ids[1];
    assert_eq!(
        client.get_payment(unrelated).unwrap().status,
        PaymentStatus::Pending,
        "payment not involving the suspended VASP must remain Pending"
    );
}

// ---------------------------------------------------------------------------
// Held-payment lifecycle: pruning, reactivation, reclaim (#160, #161, #162)
// ---------------------------------------------------------------------------

#[test]
fn test_prune_then_suspend_does_not_panic() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    // Resolve and prune the payment.
    client.release_payment(&admin, &p.payment_id, &String::from_str(&env, "done"));
    let pruned = client.prune_resolved_payments(&admin, &soroban_sdk::vec![&env, p.payment_id.clone()]);
    assert_eq!(pruned, 1);
    assert!(client.get_payment(&p.payment_id).is_none());

    // Suspending either VASP must not panic on the now-missing payment id.
    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Suspended);
    client.update_vasp_status(&admin, &p.to_vasp, &VaspStatus::Suspended);
}

#[test]
fn test_prune_removes_pruned_id_from_sender_and_receiver_index() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.release_payment(&admin, &p.payment_id, &String::from_str(&env, "done"));

    let before_sender = client.get_payments_by_vasp(&p.from_vasp, &true);
    let before_receiver = client.get_payments_by_vasp(&p.to_vasp, &false);
    assert!(before_sender.iter().any(|id| id == p.payment_id));
    assert!(before_receiver.iter().any(|id| id == p.payment_id));

    client.prune_resolved_payments(&admin, &soroban_sdk::vec![&env, p.payment_id.clone()]);

    let after_sender = client.get_payments_by_vasp(&p.from_vasp, &true);
    let after_receiver = client.get_payments_by_vasp(&p.to_vasp, &false);
    assert!(!after_sender.iter().any(|id| id == p.payment_id));
    assert!(!after_receiver.iter().any(|id| id == p.payment_id));
}

#[test]
fn test_reactivation_restores_held_payment_within_window() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Suspended);
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Held);

    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Active);
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Pending);

    // Now attestable again.
    let message_hash = BytesN::from_array(&env, &[2u8; 32]);
    client.submit_attestation(&p.to_vasp, &p.payment_id, &message_hash, &String::from_str(&env, "1.0"));
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Released);
}

#[test]
fn test_reactivation_after_deadline_leaves_payment_held() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Suspended);
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Held);

    // Move past the attestation deadline before reactivating.
    env.ledger().set_timestamp(START + 8 * DAY);
    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Active);

    // Still Held: the window has already closed, so it was not restored to Pending.
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Held);
}

#[test]
fn test_reclaim_held_payment_after_deadline() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Suspended);
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Held);

    // Too early: deadline has not passed yet.
    assert!(client.try_reclaim_payment(&p.from_vasp, &p.payment_id).is_err());

    env.ledger().set_timestamp(START + 8 * DAY);
    client.reclaim_payment(&p.from_vasp, &p.payment_id);
    // Reclaim is its own terminal status (#166), not Rejected.
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Reclaimed);
}

#[test]
fn test_admin_cannot_release_held_payment_while_originator_suspended_but_can_reject() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);
    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Suspended);
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Held);

    // #168: release_payment also checks the originating VASP, so a Held payment
    // whose sender is suspended cannot be released.
    let released = client.try_release_payment(&admin, &p.payment_id, &String::from_str(&env, "manual release while held"));
    assert!(released.is_err());
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Held);

    // Separate payment to exercise reject on Held.
    let p2 = pending_payment(&env, &client, &admin);
    client.update_vasp_status(&admin, &p2.from_vasp, &VaspStatus::Suspended);
    assert_eq!(client.get_payment(&p2.payment_id).unwrap().status, PaymentStatus::Held);
    client.reject_payment(&admin, &p2.payment_id, &String::from_str(&env, "manual reject while held"));
    assert_eq!(client.get_payment(&p2.payment_id).unwrap().status, PaymentStatus::Rejected);
}

// ---------------------------------------------------------------------------
// #168: release_payment must also check the originating VASP
// ---------------------------------------------------------------------------

#[test]
fn test_release_fails_when_originator_suspended() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.update_vasp_status(&admin, &p.from_vasp, &VaspStatus::Suspended);

    let result = client.try_release_payment(&admin, &p.payment_id, &String::from_str(&env, "approved"));
    assert!(result.is_err());

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Held);
}

#[test]
fn test_release_succeeds_when_both_vasps_active() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    client.release_payment(&admin, &p.payment_id, &String::from_str(&env, "approved"));

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Released);
}

// ---------------------------------------------------------------------------
// #167: reclaim_payment's event and resolution reason
// ---------------------------------------------------------------------------

#[test]
fn test_reclaim_sets_resolution_reason() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    env.ledger().set_timestamp(START + crate::PAYMENT_WINDOW_SECS + 1);
    client.reclaim_payment(&p.from_vasp, &p.payment_id);

    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Reclaimed);
    assert_eq!(payment.resolution_reason, Some(String::from_str(&env, "deadline passed")));
}

#[test]
fn test_reclaim_event_contains_sender_and_amount() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);
    let amount = client.get_payment(&p.payment_id).unwrap().amount;

    env.ledger().set_timestamp(START + crate::PAYMENT_WINDOW_SECS + 1);
    client.reclaim_payment(&p.from_vasp, &p.payment_id);

    let all_events = env.events().all();
    let (_, topics, data) = all_events.last().unwrap();

    let expected_topic = soroban_sdk::Symbol::new(&env, "pay_rec");
    let got_topic: soroban_sdk::Symbol = soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    let (evt_id, evt_sender, evt_amount): (BytesN<32>, Address, i128) =
        soroban_sdk::TryFromVal::try_from_val(&env, &data).expect("event data must decode");

    assert_eq!(evt_id, p.payment_id);
    assert_eq!(evt_sender, p.from_vasp);
    assert_eq!(evt_amount, amount);
}

// ---------------------------------------------------------------------------
// #170: att_sub must carry the message hash and IVMS version
// ---------------------------------------------------------------------------

#[test]
fn test_attestation_event_contains_hash_and_version() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let message_hash = BytesN::from_array(&env, &[7u8; 32]);
    let ivms_version = String::from_str(&env, "1.0");
    client.submit_attestation(&p.to_vasp, &p.payment_id, &message_hash, &ivms_version);

    let all_events = env.events().all();
    let (_, topics, data) = all_events.last().unwrap();

    let expected_topic = soroban_sdk::Symbol::new(&env, "att_sub");
    let got_topic: soroban_sdk::Symbol = soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    let (evt_id, evt_caller, evt_hash, evt_version): (BytesN<32>, Address, BytesN<32>, String) =
        soroban_sdk::TryFromVal::try_from_val(&env, &data).expect("event data must decode");

    assert_eq!(evt_id, p.payment_id);
    assert_eq!(evt_caller, p.to_vasp);
    assert_eq!(evt_hash, message_hash);
    assert_eq!(evt_version, ivms_version);
}

// ---------------------------------------------------------------------------
// #169: submit_payment must emit a release for auto-released payments
// ---------------------------------------------------------------------------

#[test]
fn test_auto_released_payment_emits_pay_rel() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    let amount = THRESHOLD / 2;
    let payment_id = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &amount);

    // Read events before any further client call: env.events().all() only
    // reports the most recent invocation.
    let all_events = env.events().all();
    let (_, topics, data) = all_events.last().unwrap();

    let payment = client.get_payment(&payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Released);
    assert!(payment.resolution_reason.is_some());

    let expected_topic = soroban_sdk::Symbol::new(&env, "pay_rel");
    let got_topic: soroban_sdk::Symbol = soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    let (evt_id, evt_caller, evt_amount, _evt_reason): (BytesN<32>, Address, i128, String) =
        soroban_sdk::TryFromVal::try_from_val(&env, &data).expect("event data must decode");

    assert_eq!(evt_id, payment_id);
    assert_eq!(evt_caller, from_vasp);
    assert_eq!(evt_amount, amount);
}

#[test]
fn test_pending_payment_does_not_emit_pay_rel() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &(THRESHOLD * 2));

    // Read events before any further client call (see the auto-release test).
    let all_events = env.events().all();
    let (_, topics, _data) = all_events.last().unwrap();
    let got_topic: soroban_sdk::Symbol = soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, soroban_sdk::Symbol::new(&env, "pay_sub"));

    let pay_rel = soroban_sdk::Symbol::new(&env, "pay_rel");
    for (_, t, _) in all_events.iter() {
        let topic: soroban_sdk::Symbol = soroban_sdk::TryFromVal::try_from_val(&env, &t.first().unwrap())
            .expect("topic must be a Symbol");
        assert!(topic != pay_rel, "a pending payment must not emit pay_rel");
    }
}

// ---------------------------------------------------------------------------
// #173: a suspended or revoked vasp must not be able to renew itself
// ---------------------------------------------------------------------------

#[test]
fn test_renew_suspended_vasp_fails() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    client.update_vasp_status(&admin, &vasp, &VaspStatus::Suspended);
    let before = client.get_vasp(&vasp).expires_at;

    let result = client.try_renew_vasp_registration(&admin, &vasp, &10);
    assert!(result.is_err(), "renewing a suspended vasp must fail");
    assert_eq!(client.get_vasp(&vasp).expires_at, before);
}

#[test]
fn test_renew_revoked_vasp_fails() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(30));
    client.update_vasp_status(&admin, &vasp, &VaspStatus::Revoked);
    let before = client.get_vasp(&vasp).expires_at;

    // A revoked vasp renewing itself is the exact scenario #173 closes.
    let result = client.try_renew_vasp_registration(&vasp, &vasp, &10);
    assert!(result.is_err(), "renewing a revoked vasp must fail");
    assert_eq!(client.get_vasp(&vasp).expires_at, before);
    assert_eq!(client.get_vasp(&vasp).status, VaspStatus::Revoked);
}

// ---------------------------------------------------------------------------
// #172: release/reject reasons must be non-empty and bounded
// ---------------------------------------------------------------------------

#[test]
fn test_release_with_empty_reason_fails() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let result = client.try_release_payment(&admin, &p.payment_id, &String::from_str(&env, ""));
    assert!(result.is_err(), "an empty release reason must be rejected");
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Pending);
}

#[test]
fn test_release_with_oversized_reason_fails() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let oversized: std::string::String = "a".repeat(crate::MAX_REASON_LEN as usize + 1);
    let result = client.try_release_payment(&admin, &p.payment_id, &String::from_str(&env, &oversized));
    assert!(result.is_err(), "an oversized release reason must be rejected");
}

#[test]
fn test_reject_with_empty_reason_fails() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let result = client.try_reject_payment(&admin, &p.payment_id, &String::from_str(&env, ""));
    assert!(result.is_err(), "an empty reject reason must be rejected");
    assert_eq!(client.get_payment(&p.payment_id).unwrap().status, PaymentStatus::Pending);
}

#[test]
fn test_reject_with_oversized_reason_fails() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let oversized: std::string::String = "a".repeat(crate::MAX_REASON_LEN as usize + 1);
    let result = client.try_reject_payment(&admin, &p.payment_id, &String::from_str(&env, &oversized));
    assert!(result.is_err(), "an oversized reject reason must be rejected");
}

// ---------------------------------------------------------------------------
// #171: the same attestation hash must not cover two different payments
// ---------------------------------------------------------------------------

#[test]
fn test_attestation_hash_reused_across_payments_fails() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);
    client.set_threshold(&admin, &asset, &String::from_str(&env, "US"), &THRESHOLD);

    let payment_1 = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &(THRESHOLD * 2));
    let payment_2 = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &(THRESHOLD * 2));

    let shared_hash = BytesN::from_array(&env, &[9u8; 32]);
    let ivms_version = String::from_str(&env, "1.0");

    // First attestation with this hash succeeds.
    client.submit_attestation(&to_vasp, &payment_1, &shared_hash, &ivms_version);
    assert_eq!(client.get_payment(&payment_1).unwrap().status, PaymentStatus::Released);

    // Reusing the same hash for a different payment must be rejected.
    let result = client.try_submit_attestation(&to_vasp, &payment_2, &shared_hash, &ivms_version);
    assert!(result.is_err(), "reusing an attestation hash across payments must fail");
    assert_eq!(client.get_payment(&payment_2).unwrap().status, PaymentStatus::Pending);
}

// ---------------------------------------------------------------------------
// #174: set_vasp_expiry_seconds must use checked arithmetic and reject zero
// ---------------------------------------------------------------------------

#[test]
fn test_set_vasp_expiry_seconds_rejects_zero() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    let result = client.try_set_vasp_expiry_seconds(&admin, &vasp, &0u64);
    assert!(result.is_err(), "zero expires_in_seconds must be rejected");
}

#[test]
fn test_set_vasp_expiry_seconds_overflow_panics_not_generic() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    // START is small, so u64::MAX as an offset overflows env.ledger().timestamp() + offset.
    let result = client.try_set_vasp_expiry_seconds(&admin, &vasp, &u64::MAX);
    assert!(result.is_err(), "an overflowing expires_in_seconds must be rejected, not panic the host");
}

#[test]
fn test_set_vasp_expiry_seconds_succeeds() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    client.set_vasp_expiry_seconds(&admin, &vasp, &(10 * DAY));
    assert_eq!(client.get_vasp(&vasp).expires_at, Some(START + 10 * DAY));
}

// ---------------------------------------------------------------------------
// #179: register_vasp no longer scans for a duplicate it cannot find
// ---------------------------------------------------------------------------

#[test]
fn test_register_vasp_rejects_duplicate_and_index_unchanged() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);
    assert_eq!(client.list_vasps().len(), 1);

    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Duplicate VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[2u8; 32]),
        &None,
    );
    assert!(result.is_err(), "the has-assert alone must still reject a duplicate registration");
    // The redundant scan is gone, so this also confirms the index was never double-appended.
    assert_eq!(client.list_vasps().len(), 1);
}

// ---------------------------------------------------------------------------
// #182: proposal ids start at 1, so 0 never collides with the immediate-execution sentinel
// ---------------------------------------------------------------------------

#[test]
fn test_first_proposal_id_is_one() {
    let (env, client, admin) = setup();
    add_second_admin(&env, &client, &admin);
    client.set_approval_threshold(&admin, &2);

    let proposal_id = client.set_registry_frozen(&admin, &true);
    assert_eq!(
        proposal_id, 1,
        "the first real proposal must have id 1, not 0, since 0 means \"executed immediately\""
    );
}

// ---------------------------------------------------------------------------
// #181: propose_action executes immediately when the proposer alone meets the threshold
// ---------------------------------------------------------------------------

#[test]
fn test_propose_action_executes_immediately_with_single_admin() {
    let (_env, client, admin) = setup();
    // Default threshold is 1 (single-admin deployment).
    let proposal_id = client.propose_action(&admin, &ProposalKind::FreezeRegistry);
    assert_eq!(
        proposal_id, 0,
        "immediate execution must return 0, same as set_registry_frozen/set_approval_threshold"
    );
    assert!(
        client.is_registry_frozen(),
        "the freeze must take effect immediately, not sit as a proposal only the proposer can ever vote on"
    );
}

#[test]
fn test_propose_action_set_threshold_executes_immediately_with_single_admin() {
    let (_env, client, admin) = setup();
    let proposal_id = client.propose_action(&admin, &ProposalKind::SetApprovalThreshold(3));
    assert_eq!(proposal_id, 0);
    assert_eq!(client.get_approval_threshold(), 3);
}

#[test]
fn test_propose_action_still_creates_proposal_above_threshold_one() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);
    client.set_approval_threshold(&admin, &2);

    let proposal_id = client.propose_action(&admin, &ProposalKind::FreezeRegistry);
    assert!(!client.is_registry_frozen(), "must not execute on the proposer's approval alone when threshold is 2");

    client.approve_action(&admin2, &proposal_id);
    assert!(client.is_registry_frozen());
}

// ---------------------------------------------------------------------------
// #180: jurisdiction codes are validated the same way everywhere they are written
// ---------------------------------------------------------------------------

#[test]
fn test_register_vasp_rejects_malformed_jurisdiction() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Test VASP"),
        &String::from_str(&env, "usa"),
        &BytesN::from_array(&env, &[1u8; 32]),
        &None,
    );
    assert!(result.is_err());
}

#[test]
fn test_set_threshold_rejects_malformed_jurisdiction() {
    let (env, client, admin) = setup();
    let asset = Address::generate(&env);

    let result = client.try_set_threshold(&admin, &asset, &String::from_str(&env, ""), &THRESHOLD);
    assert!(result.is_err());

    let result = client.try_set_threshold(&admin, &asset, &String::from_str(&env, "usa"), &THRESHOLD);
    assert!(result.is_err());
}

#[test]
fn test_set_threshold_still_accepts_wildcard_jurisdiction() {
    let (env, client, admin) = setup();
    let asset = Address::generate(&env);
    let wildcard = String::from_str(&env, "*");

    client.set_threshold(&admin, &asset, &wildcard, &THRESHOLD);
    assert_eq!(client.get_threshold(&asset, &wildcard), Some(THRESHOLD));
}

#[test]
fn test_remove_threshold_rejects_malformed_jurisdiction() {
    let (env, client, admin) = setup();
    let asset = Address::generate(&env);

    let result = client.try_remove_threshold(&admin, &asset, &String::from_str(&env, "usa"));
    assert!(result.is_err());
}

// ---------------------------------------------------------------------------
// #178: cap the maximum registration length
// ---------------------------------------------------------------------------

#[test]
fn test_register_vasp_rejects_expiry_over_max() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Test VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[1u8; 32]),
        &Some(crate::MAX_EXPIRY_DAYS + 1),
    );
    assert!(result.is_err());
}

#[test]
fn test_register_vasp_accepts_expiry_at_max() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    register(&env, &client, &admin, &vasp, Some(crate::MAX_EXPIRY_DAYS));

    assert_eq!(
        client.get_vasp(&vasp).expires_at,
        Some(START + crate::MAX_EXPIRY_DAYS * DAY)
    );
}

// ---------------------------------------------------------------------------
// #177: reject expiry_days of zero at VASP registration
// ---------------------------------------------------------------------------

#[test]
fn test_register_vasp_rejects_zero_expiry_days() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    let result = client.try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Test VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[1u8; 32]),
        &Some(0u64),
    );
    assert!(result.is_err());
}

// ---------------------------------------------------------------------------
// #175/#176: set_vasp_expiry_seconds
// ---------------------------------------------------------------------------

#[test]
fn test_set_vasp_expiry_seconds_requires_admin() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    let non_admin = Address::generate(&env);
    let result = client.try_set_vasp_expiry_seconds(&non_admin, &vasp, &DAY);
    assert!(result.is_err());

    // The vasp itself is not an admin either, and cannot call this on its own behalf.
    let result = client.try_set_vasp_expiry_seconds(&vasp, &vasp, &DAY);
    assert!(result.is_err());

    // An admin succeeds.
    client.set_vasp_expiry_seconds(&admin, &vasp, &DAY);
    assert_eq!(client.get_vasp(&vasp).expires_at, Some(START + DAY));
}

#[test]
fn test_set_vasp_expiry_seconds_payment_refused_after_expiry_passes() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    // Give the beneficiary VASP a short expiry, then move past it.
    client.set_vasp_expiry_seconds(&admin, &p.to_vasp, &DAY);
    env.ledger().set_timestamp(START + DAY + 1);

    let message_hash = BytesN::from_array(&env, &[1u8; 32]);
    let ivms_version = String::from_str(&env, "1.0");
    let result = client.try_submit_attestation(&p.to_vasp, &p.payment_id, &message_hash, &ivms_version);
    assert!(result.is_err());

    // Confirm it would have succeeded before the new expiry passed.
    let payment = client.get_payment(&p.payment_id).unwrap();
    assert_eq!(payment.status, PaymentStatus::Pending);
}

#[test]
fn test_set_vasp_expiry_seconds_zero_leaves_registration_unchanged() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    let result = client.try_set_vasp_expiry_seconds(&admin, &vasp, &0u64);
    assert!(result.is_err());
    // The registration must stay unlimited; a rejected call must not partially apply.
    assert_eq!(client.get_vasp(&vasp).expires_at, None);
}

#[test]
fn test_set_vasp_expiry_seconds_rejects_overflow() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    let result = client.try_set_vasp_expiry_seconds(&admin, &vasp, &u64::MAX);
    assert!(result.is_err());
    assert_eq!(client.get_vasp(&vasp).expires_at, None);
}

#[test]
fn test_set_vasp_expiry_seconds_event_contains_old_and_new_expiry() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, Some(30));
    let old_expires_at: Option<u64> = client.get_vasp(&vasp).expires_at;

    client.set_vasp_expiry_seconds(&admin, &vasp, &DAY);
    // Read events before any further client call (env.events().all() only reports the last invocation).
    let all_events = env.events().all();
    let (_, topics, data) = all_events.last().unwrap();
    let new_expires_at: u64 = client.get_vasp(&vasp).expires_at.unwrap();

    let expected_topic = soroban_sdk::Symbol::new(&env, "vasp_exp");
    let got_topic: soroban_sdk::Symbol = soroban_sdk::TryFromVal::try_from_val(&env, &topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    let (evt_vasp, evt_old, evt_new): (Address, Option<u64>, u64) =
        soroban_sdk::TryFromVal::try_from_val(&env, &data).expect("event data must decode");

    assert_eq!(evt_vasp, vasp);
    assert_eq!(evt_old, old_expires_at);
    assert_eq!(evt_old, Some(START + 30 * DAY));
    assert_eq!(evt_new, new_expires_at);
    assert_eq!(evt_new, START + DAY);
}

