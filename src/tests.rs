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
    let new_expires_at: Option<u64> = client.get_vasp(&vasp).expires_at;

    // env.events().all() returns (contract_id, topics: Vec<Val>, data: Val).
    let all_events = env.events().all();
    let (_, topics, data) = all_events.last().unwrap();

    // Confirm the event topic is "vasp_renew".
    let expected_topic = soroban_sdk::Symbol::new(&env, "vasp_renew");
    let got_topic = soroban_sdk::Symbol::try_from_val(&env, topics.first().unwrap())
        .expect("topic must be a Symbol");
    assert_eq!(got_topic, expected_topic);

    // Decode the data tuple: (Address, Address, Option<u64>, Option<u64>).
    let (evt_vasp, _evt_caller, evt_old, evt_new): (Address, Address, Option<u64>, Option<u64>) =
        soroban_sdk::TryFromVal::try_from_val(&env, data).expect("event data must decode");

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
// Payment index sharding (#187) and page-size/cursor capping (#188)
// ---------------------------------------------------------------------------

#[test]
fn test_payment_index_shards_across_pages_for_thousands_of_payments() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);

    // PIDX_PAGE_SIZE is 200, so 2500 payments span 13 underlying pages.
    const TOTAL: u32 = 2_500;
    let mut expected_ids: std::vec::Vec<BytesN<32>> = std::vec::Vec::new();
    for _ in 0..TOTAL {
        let payment_id = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &1);
        expected_ids.push(payment_id);
    }

    let all = client.get_payments_by_vasp(&from_vasp, &true);
    assert_eq!(all.len(), TOTAL);
    for (i, id) in expected_ids.iter().enumerate() {
        assert_eq!(all.get(i as u32).unwrap(), *id, "mismatch at index {i}");
    }

    // Slice a window that crosses the page-0/page-1 boundary at index 200.
    let (page, next) = client.get_payments_by_vasp_page(&from_vasp, &true, &195, &10);
    assert_eq!(page.len(), 10);
    for (offset, id) in page.iter().enumerate() {
        assert_eq!(id, expected_ids[195 + offset]);
    }
    assert_eq!(next, Some(205u32));

    // `to_vasp`'s receiver-side index is independent and unaffected.
    let received = client.get_payments_by_vasp(&to_vasp, &false);
    assert_eq!(received.len(), TOTAL);
}

#[test]
fn test_get_payments_by_vasp_page_clamps_oversized_limit() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);

    // 150 payments: more than MAX_PAGE_LIMIT (100), so the cap is the only
    // thing that can keep the first page's result from containing all 150.
    for _ in 0..150 {
        client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &1);
    }

    let (page, next) = client.get_payments_by_vasp_page(&from_vasp, &true, &0, &100_000u32);
    assert_eq!(page.len(), 100, "limit must be clamped to MAX_PAGE_LIMIT");
    assert_eq!(next, Some(100u32));
}

#[test]
fn test_get_payments_by_vasp_page_cursor_walks_to_none_and_matches_full_list() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);

    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);

    // 250 payments span two underlying pages (page size 200).
    for _ in 0..250 {
        client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &1);
    }

    let mut walked: soroban_sdk::Vec<BytesN<32>> = soroban_sdk::Vec::new(&env);
    let mut cursor: Option<u32> = Some(0);
    let mut calls = 0u32;
    while let Some(start) = cursor {
        let (page, next) = client.get_payments_by_vasp_page(&from_vasp, &true, &start, &100);
        for id in page.iter() {
            walked.push_back(id);
        }
        cursor = next;
        calls += 1;
        assert!(calls < 100, "cursor never reached None - infinite loop guard");
    }

    let full = client.get_payments_by_vasp(&from_vasp, &true);
    assert_eq!(walked.len(), full.len());
    for i in 0..full.len() {
        assert_eq!(walked.get(i).unwrap(), full.get(i).unwrap());
    }
}

// ---------------------------------------------------------------------------
// payment_id_to_u64 is a truncated hash, not a counter (#189)
// ---------------------------------------------------------------------------

#[test]
fn test_payment_id_to_u64_decodes_truncated_hash_not_a_counter() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);

    let id_a = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &1);
    let id_b = client.submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &1);

    // The function just decodes bytes 0..8 as little-endian - confirm that
    // directly rather than asserting it is any kind of real counter.
    let expected_a = {
        let arr = id_a.to_array();
        let mut buf = [0u8; 8];
        buf.copy_from_slice(&arr[..8]);
        u64::from_le_bytes(buf)
    };
    assert_eq!(client.payment_id_to_u64(&id_a), expected_a);

    // Two consecutively-generated IDs are independent SHA-256 outputs, so
    // their decoded u64s are not a sequential, 1-apart counter. (This is a
    // probabilistic check - a false failure here would require two SHA-256
    // outputs to coincidentally land exactly 1 apart, which is vanishingly
    // unlikely and would itself be worth investigating.)
    let decoded_a = client.payment_id_to_u64(&id_a);
    let decoded_b = client.payment_id_to_u64(&id_b);
    assert_ne!(decoded_a.wrapping_add(1), decoded_b);
}

// ---------------------------------------------------------------------------
// Auth enforcement via mock_auths, not mock_all_auths (#190)
//
// Every test below supplies NO mocked authorizations for the call under
// test, so it only passes if that call's `require_auth()` is never actually
// reached - exactly the scenario `mock_all_auths()` (used everywhere else in
// this file) hides. Each precondition is deliberately set up so the call
// would otherwise succeed, so a future regression that deletes the
// `require_auth()` call would make these tests fail instead of silently
// staying green.
// ---------------------------------------------------------------------------

#[test]
fn test_initialize_requires_auth() {
    let env = Env::default();
    env.ledger().set_timestamp(START);
    let contract_id = env.register(ComplyRailContract, ());
    let client = ComplyRailContractClient::new(&env, &contract_id);
    let admin = Address::generate(&env);

    let result = client.mock_auths(&[]).try_initialize(&admin);
    assert!(result.is_err());
}

#[test]
fn test_add_admin_requires_auth() {
    let (env, client, admin) = setup();
    let new_admin = Address::generate(&env);

    let result = client.mock_auths(&[]).try_add_admin(&admin, &new_admin);
    assert!(result.is_err());
}

#[test]
fn test_set_registry_frozen_requires_auth() {
    let (_env, client, admin) = setup();

    let result = client.mock_auths(&[]).try_set_registry_frozen(&admin, &true);
    assert!(result.is_err());
}

#[test]
fn test_set_approval_threshold_requires_auth() {
    let (_env, client, admin) = setup();

    let result = client.mock_auths(&[]).try_set_approval_threshold(&admin, &2i32);
    assert!(result.is_err());
}

#[test]
fn test_propose_action_requires_auth() {
    let (_env, client, admin) = setup();

    let result = client
        .mock_auths(&[])
        .try_propose_action(&admin, &ProposalKind::FreezeRegistry);
    assert!(result.is_err());
}

#[test]
fn test_approve_action_requires_auth() {
    let (env, client, admin) = setup();
    let admin2 = add_second_admin(&env, &client, &admin);
    client.set_approval_threshold(&admin, &2);
    // `admin` is the proposer (already approved); `admin2` has not approved
    // yet, so approving as `admin2` would otherwise succeed (and execute the
    // proposal, since 2 approvals meets the threshold of 2).
    let proposal_id = client.propose_action(&admin, &ProposalKind::FreezeRegistry);

    let result = client.mock_auths(&[]).try_approve_action(&admin2, &proposal_id);
    assert!(result.is_err());
}

#[test]
fn test_register_vasp_requires_auth() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);

    let result = client.mock_auths(&[]).try_register_vasp(
        &admin,
        &vasp,
        &String::from_str(&env, "Test VASP"),
        &String::from_str(&env, "US"),
        &BytesN::from_array(&env, &[1u8; 32]),
        &None,
    );
    assert!(result.is_err());
}

#[test]
fn test_renew_vasp_registration_requires_auth() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, Some(30));

    let result = client.mock_auths(&[]).try_renew_vasp_registration(&admin, &vasp, &10);
    assert!(result.is_err());
}

#[test]
fn test_set_vasp_expiry_seconds_requires_auth() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    let result = client
        .mock_auths(&[])
        .try_set_vasp_expiry_seconds(&admin, &vasp, &DAY);
    assert!(result.is_err());
}

#[test]
fn test_update_vasp_status_requires_auth() {
    let (env, client, admin) = setup();
    let vasp = Address::generate(&env);
    register(&env, &client, &admin, &vasp, None);

    let result = client
        .mock_auths(&[])
        .try_update_vasp_status(&admin, &vasp, &VaspStatus::Suspended);
    assert!(result.is_err());
}

#[test]
fn test_set_threshold_requires_auth() {
    let (env, client, admin) = setup();
    let asset = Address::generate(&env);
    let jurisdiction = String::from_str(&env, "US");

    let result = client
        .mock_auths(&[])
        .try_set_threshold(&admin, &asset, &jurisdiction, &THRESHOLD);
    assert!(result.is_err());
}

#[test]
fn test_remove_threshold_requires_auth() {
    let (env, client, admin) = setup();
    let asset = Address::generate(&env);
    let jurisdiction = String::from_str(&env, "US");
    client.set_threshold(&admin, &asset, &jurisdiction, &THRESHOLD);

    let result = client
        .mock_auths(&[])
        .try_remove_threshold(&admin, &asset, &jurisdiction);
    assert!(result.is_err());
}

#[test]
fn test_submit_payment_requires_auth() {
    let (env, client, admin) = setup();
    let from_vasp = Address::generate(&env);
    let to_vasp = Address::generate(&env);
    let beneficiary = Address::generate(&env);
    let asset = Address::generate(&env);
    register(&env, &client, &admin, &from_vasp, None);
    register(&env, &client, &admin, &to_vasp, None);

    let result = client
        .mock_auths(&[])
        .try_submit_payment(&from_vasp, &to_vasp, &beneficiary, &asset, &1i128);
    assert!(result.is_err());
}

#[test]
fn test_submit_attestation_requires_auth() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let result = client.mock_auths(&[]).try_submit_attestation(
        &p.to_vasp,
        &p.payment_id,
        &BytesN::from_array(&env, &[7u8; 32]),
        &String::from_str(&env, "1.0"),
    );
    assert!(result.is_err());
}

#[test]
fn test_release_payment_requires_auth() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let result = client
        .mock_auths(&[])
        .try_release_payment(&admin, &p.payment_id, &String::from_str(&env, "ok"));
    assert!(result.is_err());
}

#[test]
fn test_reject_payment_requires_auth() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);

    let result = client
        .mock_auths(&[])
        .try_reject_payment(&admin, &p.payment_id, &String::from_str(&env, "no"));
    assert!(result.is_err());
}

#[test]
fn test_reclaim_payment_requires_auth() {
    let (env, client, admin) = setup();
    let p = pending_payment(&env, &client, &admin);
    env.ledger().set_timestamp(START + crate::PAYMENT_WINDOW_SECS + DAY);

    let result = client
        .mock_auths(&[])
        .try_reclaim_payment(&p.from_vasp, &p.payment_id);
    assert!(result.is_err());
}

#[test]
fn test_prune_resolved_payments_requires_auth() {
    let (env, client, admin) = setup();

    let result = client
        .mock_auths(&[])
        .try_prune_resolved_payments(&admin, &soroban_sdk::Vec::new(&env));
    assert!(result.is_err());
}

