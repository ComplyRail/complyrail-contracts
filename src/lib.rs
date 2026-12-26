#![no_std]
#[cfg(test)]
extern crate std;

mod types;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod fuzz_tests;

use soroban_sdk::{
    contract, contracterror, contractimpl, symbol_short, Address, BytesN, Env, String,
};
use types::*;

/// How long a payment may stay pending before it can no longer be attested (#33).
const PAYMENT_WINDOW_SECS: u64 = 7 * 86400;

/// How long a governance proposal stays open for approval before it expires
/// and can no longer be approved (#184). Chosen to match the existing
/// `PAYMENT_WINDOW_SECS` magnitude used elsewhere in this contract.
const PROPOSAL_EXPIRY_SECS: u64 = 7 * 86400;
/// How long an executed proposal is kept in storage before it becomes
/// eligible for opportunistic removal (#184).
const PROPOSAL_RETENTION_SECS: u64 = 30 * 86400;

/// Errors a caller can match on, instead of a panic or a bare `None` (#46).
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum ComplyError {
    VaspNotFound = 1,
    ProposalNotFound = 2,
    AlreadyApproved = 3,
    ProposalAlreadyExecuted = 4,
    /// The proposal's approval window has passed (#184).
    ProposalExpired = 5,
}

/// Upper bound on admins, so the admin list cannot grow without limit (#67).
const MAX_ADMINS: u32 = 16;

/// Upper bound on a VASP registration's length in days, so `expiry_days`
/// cannot be used to register a VASP for an unbounded span of time (#178).
/// 3650 days (10 years) comfortably covers any real compliance registration
/// period while still being a concrete, enforceable ceiling.
const MAX_EXPIRY_DAYS: u64 = 3650;

/// Contract version. Increment on every breaking interface change.
/// Bumped to 2.0.0 for #166: `PaymentStatus` gained a new `Reclaimed` variant,
/// which changes the enum's XDR shape for any client that matches on it.
pub const VERSION: &str = "2.0.0";
/// Extend a record once it has less than this many ledgers left (#64).
const LEDGER_TTL_THRESHOLD: u32 = 100_000;
/// Extend a record to this many ledgers from now (#64).
const LEDGER_TTL_EXTEND: u32 = 500_000;
/// Upper bound on a release/reject resolution reason, in bytes (#40, #172).
const MAX_REASON_LEN: u32 = 256;

/// Maximum number of payment IDs that may be passed to a single
/// `prune_resolved_payments` call (#246). Each pruned ID rewrites two VASP
/// index pages plus the global `pay_ids` list; an unbounded batch could
/// exhaust the transaction's resource limit.
pub const MAX_PRUNE_BATCH: u32 = 100;

/// Maximum IDs held in one page of a VASP's payment index (#187). Each ID is
/// 32 bytes, so a full page is ~6.4KB of raw payload before Vec/XDR framing
/// overhead - comfortably inside a single ledger entry regardless of the
/// exact per-entry size limit on a given network, while still keeping
/// `index_payment`'s per-write cost (rewriting one page) far below the cost
/// of rewriting a VASP's entire payment history on every payment.
const PIDX_PAGE_SIZE: u32 = 200;

/// Hard ceiling on `limit` in `get_payments_by_vasp_page`, independent of
/// `PIDX_PAGE_SIZE` (#188). A caller can still request fewer, but never more,
/// regardless of how large a `limit` they pass in.
const MAX_PAGE_LIMIT: u32 = 100;

#[contract]
pub struct ComplyRailContract;

#[contractimpl]
impl ComplyRailContract {
    pub fn initialize(env: Env, admin: Address) {
        // Only the first call may set the admin list (#1).
        assert!(
            !env.storage().instance().has(&symbol_short!("init")),
            "already initialized"
        );
        env.storage().instance().set(&symbol_short!("init"), &true);
        admin.require_auth();
        let mut admins: soroban_sdk::Vec<Address> = soroban_sdk::Vec::new(&env);
        env.storage()
            .instance()
            .set(&(symbol_short!("admin"), admin.clone()), &true);
        admins.push_back(admin.clone());
        env.storage()
            .instance()
            .set(&symbol_short!("admins"), &admins);
        env.storage()
            .instance()
            .set(&symbol_short!("min_appr"), &1i32);
        env.events()
            .publish((symbol_short!("init"),), (admin, 1i32));
    }

    pub fn add_admin(env: Env, caller: Address, new_admin: Address) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        let mut admins: soroban_sdk::Vec<Address> = env
            .storage()
            .instance()
            .get(&symbol_short!("admins"))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env));

        for admin in admins.iter() {
            assert!(admin != new_admin, "admin already exists");
        }

        assert!(admins.len() < MAX_ADMINS, "admin list is full");
        env.storage()
            .instance()
            .set(&(symbol_short!("admin"), new_admin.clone()), &true);
        admins.push_back(new_admin.clone());
        env.storage()
            .instance()
            .set(&symbol_short!("admins"), &admins);
        env.events()
            .publish((symbol_short!("adm_add"),), (new_admin.clone(), caller));
    }

    /// Emergency switch: while frozen, no new payments can be submitted (#49).
    ///
    /// When `min_appr == 1` the freeze takes effect immediately. When
    /// `min_appr > 1` a proposal is created that requires that many admin
    /// approvals before it executes. Returns the proposal ID (a u32 counter)
    /// so the caller can share it with co-signers. When the threshold is 1
    /// the returned ID is `0` (unused).
    pub fn set_registry_frozen(env: Env, caller: Address, frozen: bool) -> u32 {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        let min_appr = Self::get_min_approvals(&env);
        if min_appr <= 1 {
            Self::execute_set_frozen(&env, frozen);
            return 0;
        }

        let kind = if frozen {
            ProposalKind::FreezeRegistry
        } else {
            ProposalKind::UnfreezeRegistry
        };
        Self::create_proposal(&env, caller, kind)
    }

    pub fn is_registry_frozen(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&symbol_short!("frozen"))
            .unwrap_or(false)
    }

    pub fn get_admins(env: Env) -> soroban_sdk::Vec<Address> {
        env.storage()
            .instance()
            .get(&symbol_short!("admins"))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env))
    }

    /// Change the minimum number of admin approvals required for sensitive
    /// governance operations (freeze/unfreeze, and threshold changes).
    ///
    /// When `min_appr == 1` the change takes effect immediately. When
    /// `min_appr > 1` a proposal is created first. Returns the proposal ID.
    pub fn set_approval_threshold(env: Env, caller: Address, threshold: i32) -> u32 {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        assert!(threshold > 0, "threshold must be positive");

        let min_appr = Self::get_min_approvals(&env);
        if min_appr <= 1 {
            Self::execute_set_threshold(&env, threshold);
            return 0;
        }

        Self::create_proposal(&env, caller, ProposalKind::SetApprovalThreshold(threshold))
    }

    /// Returns the minimum number of admin approvals required for sensitive operations.
    pub fn get_approval_threshold(env: Env) -> i32 {
        Self::get_min_approvals(&env)
    }

    // -----------------------------------------------------------------------
    // Proposal flow
    // -----------------------------------------------------------------------

    /// Open a governance proposal. Any admin can call this; the caller
    /// automatically counts as the first approval.
    ///
    /// When `min_appr == 1` the proposer's own approval already meets the
    /// threshold, so the action executes immediately instead of being left as
    /// a proposal the proposer can never push over the line themselves
    /// (`approve_action` would reject their own second vote as already
    /// approved) (#181). This matches how `set_registry_frozen` and
    /// `set_approval_threshold` already behave at threshold 1. Returns `0`
    /// in that case, same as those two entry points; otherwise returns the
    /// numeric proposal ID (starting at 1, see #182).
    pub fn propose_action(env: Env, caller: Address, kind: ProposalKind) -> u32 {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        // Validate the proposed threshold before it enters the proposal queue,
        // so the same value that set_approval_threshold rejects directly cannot
        // reach execute_set_threshold through the proposal path (#243).
        if let ProposalKind::SetApprovalThreshold(threshold) = &kind {
            assert!(*threshold > 0, "threshold must be positive");
        }

        let min_appr = Self::get_min_approvals(&env);
        if min_appr <= 1 {
            Self::execute_proposal(&env, &kind);
            return 0;
        }

        Self::create_proposal(&env, caller, kind)
    }

    /// Record an admin's approval for `proposal_id`.
    ///
    /// If this approval meets the `min_appr` threshold the proposal executes
    /// immediately and `executed` is set to `true`. Calling this again on an
    /// already-executed proposal returns `ProposalAlreadyExecuted`.
    pub fn approve_action(
        env: Env,
        caller: Address,
        proposal_id: u32,
    ) -> Result<bool, ComplyError> {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        let key = (symbol_short!("prop"), proposal_id);
        let mut proposal: Proposal = env
            .storage()
            .instance()
            .get(&key)
            .ok_or(ComplyError::ProposalNotFound)?;

        if proposal.executed {
            return Err(ComplyError::ProposalAlreadyExecuted);
        }

        // A proposal whose approval window has passed can no longer collect
        // approvals, so an approval given months earlier cannot trigger it (#184).
        if env.ledger().timestamp() > proposal.expires_at {
            return Err(ComplyError::ProposalExpired);
        }

        // Guard against double-voting.
        for existing in proposal.approvals.iter() {
            if existing == caller {
                return Err(ComplyError::AlreadyApproved);
            }
        }

        proposal.approvals.push_back(caller.clone());

        // Use the threshold captured when the proposal was created, not
        // whatever the live threshold happens to be now (#183).
        let ready = proposal.approvals.len() as i32 >= proposal.required_approvals;

        if ready {
            proposal.executed = true;
            proposal.executed_at = Some(env.ledger().timestamp());
            env.storage().instance().set(&key, &proposal);
            Self::execute_proposal(&env, &proposal.kind);
            env.events()
                .publish((symbol_short!("prop_exe"),), (proposal_id, caller));
            Ok(true)
        } else {
            env.storage().instance().set(&key, &proposal);
            env.events().publish(
                (symbol_short!("prop_apr"),),
                (proposal_id, caller, proposal.approvals.len()),
            );
            Ok(false)
        }
    }

    /// Retrieve a proposal by ID, or `None` if it does not exist.
    pub fn get_proposal(env: Env, proposal_id: u32) -> Option<Proposal> {
        env.storage()
            .instance()
            .get(&(symbol_short!("prop"), proposal_id))
    }

    pub fn register_vasp(
        env: Env,
        caller: Address,
        vasp: Address,
        name: String,
        jurisdiction: String,
        public_key: BytesN<32>,
        expiry_days: Option<u64>,
    ) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        // An all-zero key cannot be a real public key (#12).
        assert!(
            public_key.to_array() != [0u8; 32],
            "public key must not be all zeros"
        );

        // A public key already in use by another VASP must be refused, so
        // encrypted IVMS101 payloads addressed by key cannot reach the wrong
        // recipient (#261).
        let pk_index_key = (symbol_short!("pk_idx"), public_key.clone());
        assert!(
            !env.storage().instance().has(&pk_index_key),
            "public key already registered by another vasp"
        );

        Self::validate_jurisdiction(&env, &jurisdiction, false);

        // Re-registering an existing VASP would overwrite its status and expiry (#3).
        assert!(
            !env.storage().persistent().has(&vasp),
            "vasp already registered"
        );
        assert!(
            !Self::is_admin(&env, &vasp),
            "an admin cannot be registered as a vasp"
        );

        if let Some(days) = expiry_days {
            // Zero would set expires_at to "now", making the VASP ineligible
            // for any payment the instant it is registered (#177).
            assert!(days > 0, "expiry_days must be positive");
            // An unbounded registration length defeats the point of an expiry (#178).
            assert!(
                days <= MAX_EXPIRY_DAYS,
                "expiry_days exceeds MAX_EXPIRY_DAYS"
            );
        }

        let expiry = expiry_days.map(|days| {
            days.checked_mul(86400)
                .and_then(|secs| env.ledger().timestamp().checked_add(secs))
                .expect("expiry overflow")
        });

        let entry = VaspEntry {
            address: vasp.clone(),
            name,
            jurisdiction,
            public_key,
            status: VaspStatus::Active,
            added_at: env.ledger().timestamp(),
            expires_at: expiry,
            updated_at: env.ledger().timestamp(),
        };

        env.storage().persistent().set(&vasp, &entry);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&vasp, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);

        // Record the public key → VASP address mapping so duplicate-key
        // registrations can be detected on future calls (#261).
        env.storage().instance().set(&pk_index_key, &vasp);

        // Keep an enumerable index of registered VASPs (#41).
        // No duplicate scan here: the `has` assert above already guarantees `vasp`
        // is not yet registered, and persistent storage and this index are always
        // written together in this function, so a scan can never find a match (#179).
        let mut vasps: soroban_sdk::Vec<Address> = env
            .storage()
            .instance()
            .get(&symbol_short!("vasps"))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env));
        vasps.push_back(vasp.clone());
        env.storage()
            .instance()
            .set(&symbol_short!("vasps"), &vasps);

        env.events()
            .publish((symbol_short!("vasp_reg"),), (vasp.clone(), caller));
    }

    pub fn list_vasps(env: Env) -> soroban_sdk::Vec<Address> {
        env.storage()
            .instance()
            .get(&symbol_short!("vasps"))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env))
    }

    /// Permissionlessly refresh the persistent TTL of a VASP registration.
    /// Missing entries are ignored so stale keep-alive calls are harmless.
    pub fn bump_vasp_ttl(env: Env, vasp: Address) {
        if env.storage().persistent().has(&vasp) {
            env.storage().persistent().extend_ttl(&vasp, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        }
    }

    /// Permissionlessly refresh one VASP payment index, including its count
    /// entry and all existing fixed-size pages.
    pub fn bump_payment_index_ttl(env: Env, vasp: Address, as_sender: bool) {
        Self::bump_index_ttl(&env, &vasp, as_sender);
    }

    pub fn renew_vasp_registration(env: Env, caller: Address, vasp: Address, extension_days: u64) {
        caller.require_auth();
        assert!(
            Self::is_admin(&env, &caller) || caller == vasp,
            "unauthorized: only admin or the vasp may renew"
        );

        // Zero days would leave the registration unchanged (or move an expired
        // VASP's expiry to exactly now) while still emitting a vasp_renew event,
        // producing event noise with no meaningful effect (#245).
        assert!(extension_days > 0, "extension_days must be positive");

        let mut entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&vasp)
            .expect("vasp not found");

        // A suspended or revoked VASP must not be able to extend its own
        // expiry while its status stays non-Active (#173).
        assert!(entry.status == VaspStatus::Active, "vasp not active");

        // Capture the expiry before mutation so we can include it in the event (#16).
        let old_expires_at = entry.expires_at;

        // Unlimited registrations stay unlimited. Limited ones extend from
        // max(now, expires_at) so renewing an expired VASP makes it valid again.
        if let Some(current_expiry) = entry.expires_at {
            let now = env.ledger().timestamp();
            let base = if current_expiry > now {
                current_expiry
            } else {
                now
            };
            let extension = extension_days
                .checked_mul(86400)
                .and_then(|secs| base.checked_add(secs))
                .expect("expiry overflow");
            entry.expires_at = Some(extension);
        }
        entry.updated_at = env.ledger().timestamp();

        env.storage().persistent().set(&vasp, &entry);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&vasp, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        // Payload includes old and new expires_at so indexers need no extra read (#16).
        // `symbol_short!` allows at most 9 characters, so build this 10-character topic with `Symbol::new`.
        env.events().publish(
            (soroban_sdk::Symbol::new(&env, "vasp_renew"),),
            (vasp.clone(), caller, old_expires_at, entry.expires_at),
        );
    }

    /// Set a registration to expire `expires_in_seconds` from now (#47).
    ///
    /// Day-based `register_vasp` and `renew_vasp_registration` are unchanged, so
    /// existing callers keep working.
    pub fn set_vasp_expiry_seconds(
        env: Env,
        caller: Address,
        vasp: Address,
        expires_in_seconds: u64,
    ) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        // Zero would set expires_at to "now", making the VASP immediately
        // ineligible with no indication why (#176, mirrors #177's register_vasp check).
        assert!(
            expires_in_seconds > 0,
            "expires_in_seconds must be positive"
        );

        let mut entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&vasp)
            .expect("vasp not found");
        // Capture the expiry before mutation so it can be included in the event (#175).
        let old_expires_at = entry.expires_at;
        let new_expires_at = env
            .ledger()
            .timestamp()
            .checked_add(expires_in_seconds)
            .expect("expires_in_seconds overflow");
        entry.expires_at = Some(new_expires_at);
        entry.updated_at = env.ledger().timestamp();

        env.storage().persistent().set(&vasp, &entry);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&vasp, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        // Payload includes old and new expires_at so indexers need no extra read (#175).
        env.events().publish(
            (symbol_short!("vasp_exp"),),
            (vasp.clone(), old_expires_at, new_expires_at),
        );
    }

    pub fn update_vasp_status(env: Env, caller: Address, vasp: Address, status: VaspStatus) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        let mut entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&vasp)
            .expect("vasp not found");
        assert!(
            entry.status.can_transition_to(&status),
            "invalid vasp status transition"
        );
        entry.status = status;
        entry.updated_at = env.ledger().timestamp();
        env.storage().persistent().set(&vasp, &entry);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&vasp, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);

        // Pending payments touching a suspended or revoked VASP are held (#44).
        // Walk only this VASP's own sender/receiver index (#62) instead of every
        // payment id in the system, so the cost scales with the VASP's own
        // activity, not the global payment count (#163).
        if entry.status != VaspStatus::Active {
            let sent_ids = Self::get_payments_by_vasp(env.clone(), vasp.clone(), true);
            let received_ids = Self::get_payments_by_vasp(env.clone(), vasp.clone(), false);
            for payment_id in sent_ids.iter().chain(received_ids.iter()) {
                let mut payment: PaymentRecord = env
                    .storage()
                    .persistent()
                    .get(&payment_id)
                    .expect("payment not found");
                if payment.status == PaymentStatus::Pending {
                    payment.status = PaymentStatus::Held;
                    env.storage().persistent().set(&payment_id, &payment);
                    // Persistent entries expire unless extended, so every write keeps the record alive (#64).
                    env.storage().persistent().extend_ttl(
                        &payment_id,
                        LEDGER_TTL_THRESHOLD,
                        LEDGER_TTL_EXTEND,
                    );
                }
            }
        } else {
            // Reactivation: a VASP's Held payments resume as Pending if the
            // attestation window has not yet closed, so they can be attested
            // or admin-resolved again (#161). The deadline is derived from
            // `created_at`, which is untouched here, so it is preserved exactly.
            let now = env.ledger().timestamp();
            for as_sender in [true, false] {
                let ids = Self::get_payments_by_vasp(env.clone(), vasp.clone(), as_sender);
                for payment_id in ids.iter() {
                    if let Some(mut payment) = env
                        .storage()
                        .persistent()
                        .get::<_, PaymentRecord>(&payment_id)
                    {
                        if payment.status == PaymentStatus::Held
                            && now <= payment.created_at + PAYMENT_WINDOW_SECS
                        {
                            payment.status = PaymentStatus::Pending;
                            env.storage().persistent().set(&payment_id, &payment);
                            // Persistent entries expire unless extended, so every write keeps the record alive (#64).
                            env.storage().persistent().extend_ttl(
                                &payment_id,
                                LEDGER_TTL_THRESHOLD,
                                LEDGER_TTL_EXTEND,
                            );
                        }
                    }
                }
            }
        }

        // Typed payload: the VASP and its new status, so consumers need no lookup (#50).
        env.events()
            .publish((symbol_short!("vasp_upd"),), (vasp.clone(), entry.status));
    }

    /// Returns `VaspNotFound` instead of `None` for an unknown VASP (#46).
    pub fn get_vasp(env: Env, vasp: Address) -> Result<VaspEntry, ComplyError> {
        env.storage()
            .persistent()
            .get(&vasp)
            .ok_or(ComplyError::VaspNotFound)
    }

    pub fn set_threshold(
        env: Env,
        caller: Address,
        asset: Address,
        jurisdiction: String,
        amount: i128,
    ) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        assert!(amount >= 0, "threshold must not be negative");
        Self::validate_jurisdiction(&env, &jurisdiction, true);

        // One storage entry per rule, so setting one rule does not rewrite the rest (#55).
        env.storage().instance().set(
            &(symbol_short!("thr"), asset.clone(), jurisdiction.clone()),
            &amount,
        );
        // The event carries the rule's jurisdiction and amount, not only the asset (#51).
        env.events().publish(
            (symbol_short!("thr_set"),),
            (asset.clone(), jurisdiction, amount),
        );
    }

    pub fn get_threshold(env: Env, asset: Address, jurisdiction: String) -> Option<i128> {
        Self::bump_instance_ttl(&env);
        // A rule set for jurisdiction "*" applies wherever no specific rule exists (#52).
        if let Some(amount) =
            env.storage()
                .instance()
                .get(&(symbol_short!("thr"), asset.clone(), jurisdiction))
        {
            return Some(amount);
        }
        let wildcard = String::from_str(&env, "*");
        env.storage()
            .instance()
            .get(&(symbol_short!("thr"), asset, wildcard))
    }

    /// Remove a threshold rule, so the asset and jurisdiction no longer have one (#54).
    pub fn remove_threshold(env: Env, caller: Address, asset: Address, jurisdiction: String) {
        caller.require_auth();
        Self::require_admin(&env, &caller);
        Self::validate_jurisdiction(&env, &jurisdiction, true);

        let key = (symbol_short!("thr"), asset.clone(), jurisdiction.clone());
        assert!(env.storage().instance().has(&key), "threshold not found");
        env.storage().instance().remove(&key);
        Self::bump_instance_ttl(&env);

        env.events()
            .publish((symbol_short!("thr_del"),), (asset, caller, jurisdiction));
    }

    pub fn submit_payment(
        env: Env,
        from_vasp: Address,
        to_vasp: Address,
        beneficiary: Address,
        asset: Address,
        amount: i128,
    ) -> BytesN<32> {
        from_vasp.require_auth();

        // A VASP cannot pay itself (#31).
        assert!(from_vasp != to_vasp, "from_vasp and to_vasp must differ");
        assert!(amount > 0, "amount must be positive");
        assert!(
            !Self::is_admin(&env, &from_vasp) && !Self::is_admin(&env, &to_vasp),
            "an admin cannot be a payment party"
        );
        // The freeze is deliberately scoped to new submissions only, not to
        // resolving payments already in flight (#186): see the "Registry
        // freeze scope" section in README.md and SECURITY.md for the reasoning.
        assert!(!Self::is_registry_frozen(env.clone()), "registry is frozen");

        let from_entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&from_vasp)
            .expect("from_vasp not registered");
        let to_entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&to_vasp)
            .expect("to_vasp not registered");

        assert!(
            from_entry.status == VaspStatus::Active,
            "from_vasp not active"
        );
        assert!(to_entry.status == VaspStatus::Active, "to_vasp not active");

        if let Some(expires) = from_entry.expires_at {
            assert!(
                env.ledger().timestamp() < expires,
                "from_vasp registration expired"
            );
        }
        if let Some(expires) = to_entry.expires_at {
            assert!(
                env.ledger().timestamp() < expires,
                "to_vasp registration expired"
            );
        }

        let payment_id = Self::generate_payment_id(&env);

        let status = if let Some(threshold) = Self::get_threshold(
            env.clone(),
            asset.clone(),
            jurisdiction_from_vasp(&to_entry),
        ) {
            if amount < threshold {
                PaymentStatus::Released
            } else {
                PaymentStatus::Pending
            }
        } else {
            PaymentStatus::Pending
        };

        let payment = PaymentRecord {
            id: payment_id.clone(),
            from_vasp: from_vasp.clone(),
            to_vasp: to_vasp.clone(),
            beneficiary: beneficiary.clone(),
            asset: asset.clone(),
            amount,
            status,
            attestation_hash: None,
            ivms_version: None,
            created_at: env.ledger().timestamp(),
            resolved_at: if status == PaymentStatus::Released {
                Some(env.ledger().timestamp())
            } else {
                None
            },
            resolution_reason: if status == PaymentStatus::Released {
                Some(String::from_str(&env, "below threshold - auto-released"))
            } else {
                None
            },
        };

        env.storage().persistent().set(&payment_id, &payment);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&payment_id, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);

        let mut payment_ids: soroban_sdk::Vec<BytesN<32>> = env
            .storage()
            .instance()
            .get(&symbol_short!("pay_ids"))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env));
        payment_ids.push_back(payment_id.clone());
        env.storage()
            .instance()
            .set(&symbol_short!("pay_ids"), &payment_ids);
        Self::index_payment(&env, &from_vasp, true, &payment_id);
        Self::index_payment(&env, &to_vasp, false, &payment_id);

        // Amount, parties, beneficiary and asset are in the event so indexers
        // need no lookup (#38, #270).
        env.events().publish(
            (symbol_short!("pay_sub"),),
            (
                payment_id.clone(),
                from_vasp.clone(),
                to_vasp,
                asset,
                amount,
            ),
        );

        // A below-threshold payment is released in this same call, so indexers
        // watching pay_rel for the resolution outcome see it here too, instead
        // of needing special-case logic for the auto-release path (#169).
        if status == PaymentStatus::Released {
            env.events().publish(
                (symbol_short!("pay_rel"),),
                (
                    payment_id.clone(),
                    from_vasp,
                    amount,
                    String::from_str(&env, "below threshold - auto-released"),
                ),
            );
        }

        payment_id
    }

    pub fn get_payment(env: Env, payment_id: BytesN<32>) -> Option<PaymentRecord> {
        env.storage().persistent().get(&payment_id)
    }

    /// Outcome of a payment and when it was resolved, without the full record (#45).
    pub fn get_payment_status(
        env: Env,
        payment_id: BytesN<32>,
    ) -> Option<(PaymentStatus, Option<u64>)> {
        env.storage()
            .persistent()
            .get::<_, PaymentRecord>(&payment_id)
            .map(|payment| (payment.status, payment.resolved_at))
    }

    pub fn get_payment_count(env: Env) -> u64 {
        env.storage()
            .persistent()
            .get(&symbol_short!("counter"))
            .unwrap_or(0)
    }

    /// Returns the contract version string (semver).
    /// Returns a Soroban `String`, since contract functions cannot return `&str`.
    pub fn version(env: Env) -> String {
        String::from_str(&env, VERSION)
    }

    /// Decodes bytes 0-7 of a payment ID as a little-endian `u64`.
    ///
    /// Despite this function's original doc comment and `SCHEMA.md`'s
    /// original wording, the result is NOT a sequential counter. Since the
    /// `#37` fix, `generate_payment_id` hashes the counter together with the
    /// ledger timestamp and sequence via SHA-256, so every byte of a payment
    /// ID - including bytes 0-7 - is hash output, not a raw counter
    /// zero-padded into 32 bytes. The `u64` returned here is therefore a
    /// truncated hash value: deterministic and stable for a given ID, but
    /// not meaningful as a sequential or orderable counter, and two
    /// unrelated payments can coincidentally decode to nearby values (#189).
    ///
    /// This function is kept rather than removed: `SCHEMA.md` documents it
    /// as part of an agreed cross-repo contract with the `complyrail-app`
    /// dashboard (issues #121, #124), and nothing in *this* repository can
    /// confirm whether that external client still calls it. See `SCHEMA.md`
    /// for the corrected description of what it actually returns.
    pub fn payment_id_to_u64(_env: Env, payment_id: BytesN<32>) -> u64 {
        let arr = payment_id.to_array();
        let mut counter_bytes = [0u8; 8];
        counter_bytes.copy_from_slice(&arr[..8]);
        u64::from_le_bytes(counter_bytes)
    }

    pub fn get_payments_by_vasp(
        env: Env,
        vasp_address: Address,
        as_sender: bool,
    ) -> soroban_sdk::Vec<BytesN<32>> {
        Self::bump_index_ttl(&env, &vasp_address, as_sender);
        // Read the per-VASP index instead of scanning every payment (#62),
        // now stored in fixed-size pages instead of one ever-growing Vec
        // (#187). Same external behavior as before: every ID for this VASP,
        // in insertion order.
        let count: u32 = env
            .storage()
            .persistent()
            .get(&(symbol_short!("pidxcnt"), vasp_address.clone(), as_sender))
            .unwrap_or(0);

        let mut all = soroban_sdk::Vec::new(&env);
        if count == 0 {
            return all;
        }
        let page_count = (count - 1) / PIDX_PAGE_SIZE + 1;
        for page_num in 0..page_count {
            let page_key = (
                symbol_short!("pidxpg"),
                vasp_address.clone(),
                as_sender,
                page_num,
            );
            if let Some(page) = env
                .storage()
                .persistent()
                .get::<_, soroban_sdk::Vec<BytesN<32>>>(&page_key)
            {
                for id in page.iter() {
                    all.push_back(id);
                }
            }
        }
        all
    }

    /// One page of `get_payments_by_vasp`, starting at `start` and holding at
    /// most `limit` IDs, clamped to `MAX_PAGE_LIMIT` regardless of what the
    /// caller asks for (#63, #188). Reads only the underlying index pages the
    /// requested range actually spans (#187), not the whole index. Returns
    /// the page alongside `Some(next_start)` to pass as `start` for the next
    /// call, or `None` once there is nothing left to page through.
    pub fn get_payments_by_vasp_page(
        env: Env,
        vasp_address: Address,
        as_sender: bool,
        start: u32,
        limit: u32,
    ) -> (soroban_sdk::Vec<BytesN<32>>, Option<u32>) {
        Self::bump_index_ttl(&env, &vasp_address, as_sender);
        let limit = limit.min(MAX_PAGE_LIMIT);
        let count: u32 = env
            .storage()
            .persistent()
            .get(&(symbol_short!("pidxcnt"), vasp_address.clone(), as_sender))
            .unwrap_or(0);

        let mut result = soroban_sdk::Vec::new(&env);
        if limit == 0 || start >= count {
            let next = if start < count { Some(start) } else { None };
            return (result, next);
        }

        let end = start.saturating_add(limit).min(count);
        let first_page = start / PIDX_PAGE_SIZE;
        let last_page = (end - 1) / PIDX_PAGE_SIZE;

        for page_num in first_page..=last_page {
            let page_key = (
                symbol_short!("pidxpg"),
                vasp_address.clone(),
                as_sender,
                page_num,
            );
            let page: soroban_sdk::Vec<BytesN<32>> = env
                .storage()
                .persistent()
                .get(&page_key)
                .unwrap_or_else(|| soroban_sdk::Vec::new(&env));

            let page_start_global = page_num * PIDX_PAGE_SIZE;
            for local_idx in 0..page.len() {
                let global_idx = page_start_global + local_idx;
                if global_idx >= start && global_idx < end {
                    result.push_back(page.get(local_idx).unwrap());
                }
            }
        }

        let next_cursor = if end < count { Some(end) } else { None };
        (result, next_cursor)
    }

    /// Deliberately does NOT check `is_registry_frozen` (#186): a registry
    /// freeze is intended to stop new payments from entering the pipeline
    /// while an issue is investigated, not to strand payments already
    /// submitted with no way to resolve them. See README.md/SECURITY.md.
    pub fn submit_attestation(
        env: Env,
        caller_vasp: Address,
        payment_id: BytesN<32>,
        message_hash: BytesN<32>,
        ivms_version: String,
    ) {
        caller_vasp.require_auth();

        let mut payment: PaymentRecord = env
            .storage()
            .persistent()
            .get(&payment_id)
            .expect("payment not found");

        assert!(
            payment.status == PaymentStatus::Pending,
            "payment not pending"
        );
        // Attestations after the payment deadline are refused (#34).
        assert!(
            env.ledger().timestamp() <= payment.created_at + PAYMENT_WINDOW_SECS,
            "payment deadline has passed"
        );

        let to_vasp_entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&payment.to_vasp)
            .expect("to_vasp not found");

        let from_vasp_entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&payment.from_vasp)
            .expect("from_vasp not found");

        assert!(
            to_vasp_entry.status == VaspStatus::Active,
            "to_vasp not active"
        );
        assert!(
            from_vasp_entry.status == VaspStatus::Active,
            "from_vasp not active"
        );
        assert!(
            caller_vasp == payment.to_vasp,
            "only beneficiary vasp can attest"
        );

        // Expired registrations cannot attest, matching submit_payment (#42).
        let now = env.ledger().timestamp();
        if let Some(expires) = to_vasp_entry.expires_at {
            assert!(now < expires, "to_vasp registration expired");
        }
        if let Some(expires) = from_vasp_entry.expires_at {
            assert!(now < expires, "from_vasp registration expired");
        }

        assert!(
            message_hash.to_array() != [0u8; 32],
            "message_hash cannot be empty"
        );

        // IVMS version is a short version tag, such as "1.0" (#36).
        assert!(
            !ivms_version.is_empty() && ivms_version.len() <= 16,
            "ivms_version must be 1 to 16 bytes"
        );

        // An existing attestation is never overwritten (#35).
        assert!(
            payment.attestation_hash.is_none(),
            "payment already attested"
        );

        // The same IVMS101 message must not cover two different payments (#171).
        let hash_key = (symbol_short!("att_hash"), message_hash.clone());
        if let Some(existing_payment_id) =
            env.storage().persistent().get::<_, BytesN<32>>(&hash_key)
        {
            assert!(
                existing_payment_id == payment_id,
                "message_hash already used by another payment"
            );
        }
        env.storage().persistent().set(&hash_key, &payment_id);
        env.storage()
            .persistent()
            .extend_ttl(&hash_key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);

        payment.status = PaymentStatus::Released;
        payment.attestation_hash = Some(message_hash.clone());
        payment.ivms_version = Some(ivms_version.clone());
        payment.resolved_at = Some(env.ledger().timestamp());

        env.storage().persistent().set(&payment_id, &payment);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&payment_id, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        // The hash and IVMS version are in the event so an indexer needs no extra read (#170).
        env.events().publish(
            (symbol_short!("att_sub"),),
            (payment_id.clone(), caller_vasp, message_hash, ivms_version),
        );
    }

    /// Deliberately does NOT check `is_registry_frozen` (#186): see
    /// `submit_attestation`'s doc comment above for the reasoning.
    pub fn release_payment(env: Env, caller: Address, payment_id: BytesN<32>, reason: String) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        let mut payment: PaymentRecord = env
            .storage()
            .persistent()
            .get(&payment_id)
            .expect("payment not found");

        // Only a pending or held payment can be released, so a rejected or released one cannot be (#27).
        assert!(
            payment.status == PaymentStatus::Pending || payment.status == PaymentStatus::Held,
            "payment cannot be released"
        );

        // The beneficiary must still be eligible at release time (#43).
        let to_entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&payment.to_vasp)
            .expect("to_vasp not registered");
        assert!(to_entry.status == VaspStatus::Active, "to_vasp not active");
        if let Some(expires) = to_entry.expires_at {
            assert!(
                env.ledger().timestamp() < expires,
                "to_vasp registration expired"
            );
        }

        // The originator must still be eligible too, matching submit_attestation (#168).
        let from_entry: VaspEntry = env
            .storage()
            .persistent()
            .get(&payment.from_vasp)
            .expect("from_vasp not registered");
        assert!(
            from_entry.status == VaspStatus::Active,
            "from_vasp not active"
        );
        if let Some(expires) = from_entry.expires_at {
            assert!(
                env.ledger().timestamp() < expires,
                "from_vasp registration expired"
            );
        }

        // A reason must be present and bounded, same as reject_payment (#172).
        assert!(!reason.is_empty(), "reason must not be empty");
        assert!(reason.len() <= MAX_REASON_LEN, "reason too long");

        payment.status = PaymentStatus::Released;
        payment.resolved_at = Some(env.ledger().timestamp());
        payment.resolution_reason = Some(reason.clone());

        env.storage().persistent().set(&payment_id, &payment);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&payment_id, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        env.events().publish(
            (symbol_short!("pay_rel"),),
            (payment_id.clone(), caller.clone(), payment.amount, reason),
        );
    }

    /// Deliberately does NOT check `is_registry_frozen` (#186): see
    /// `submit_attestation`'s doc comment above for the reasoning.
    pub fn reject_payment(env: Env, caller: Address, payment_id: BytesN<32>, reason: String) {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        let mut payment: PaymentRecord = env
            .storage()
            .persistent()
            .get(&payment_id)
            .expect("payment not found");

        assert!(
            payment.status != PaymentStatus::Rejected,
            "payment already rejected"
        );
        assert!(
            payment.status != PaymentStatus::Released,
            "cannot reject released payment"
        );
        // Reclaimed payments used to be stored as Rejected, which already blocked
        // a second reject here; now that Reclaimed is its own status (#166), that
        // protection must be kept explicit.
        assert!(
            payment.status != PaymentStatus::Reclaimed,
            "payment already reclaimed"
        );

        // A reason must be present and bounded, same as release_payment (#40, #172).
        assert!(!reason.is_empty(), "reason must not be empty");
        assert!(reason.len() <= MAX_REASON_LEN, "reason too long");

        payment.status = PaymentStatus::Rejected;
        payment.resolved_at = Some(env.ledger().timestamp());
        payment.resolution_reason = Some(reason.clone());

        env.storage().persistent().set(&payment_id, &payment);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&payment_id, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        env.events().publish(
            (symbol_short!("pay_rej"),),
            (payment_id.clone(), caller.clone(), payment.amount, reason),
        );
    }

    /// Let the sender reclaim a payment whose attestation window has passed (#33).
    ///
    /// A `Held` payment (its VASP was suspended or revoked while pending) can
    /// also be reclaimed once the deadline passes, so a sender is not stuck
    /// waiting on a VASP that may never be reactivated (#160).
    pub fn reclaim_payment(env: Env, from_vasp: Address, payment_id: BytesN<32>) {
        from_vasp.require_auth();

        let mut payment: PaymentRecord = env
            .storage()
            .persistent()
            .get(&payment_id)
            .expect("payment not found");

        assert!(
            payment.from_vasp == from_vasp,
            "only the sender can reclaim"
        );
        assert!(
            payment.status == PaymentStatus::Pending || payment.status == PaymentStatus::Held,
            "payment not reclaimable"
        );
        assert!(
            env.ledger().timestamp() > payment.created_at + PAYMENT_WINDOW_SECS,
            "payment deadline has not passed"
        );

        // A reclaim is distinct from an admin rejection (#166).
        payment.status = PaymentStatus::Reclaimed;
        payment.resolved_at = Some(env.ledger().timestamp());
        payment.resolution_reason = Some(String::from_str(&env, "deadline passed"));

        env.storage().persistent().set(&payment_id, &payment);
        // Persistent entries expire unless extended, so every write keeps the record alive (#64).
        env.storage()
            .persistent()
            .extend_ttl(&payment_id, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        // Amount and sender are in the event, matching release/reject, so an indexer needs no extra read (#167).
        env.events().publish(
            (symbol_short!("pay_rec"),),
            (payment_id.clone(), from_vasp, payment.amount),
        );
    }

    /// Remove resolved payments from active storage (#66).
    ///
    /// The admin lists the payment IDs. Only released, rejected, or reclaimed
    /// (#166) payments are removed. Returns how many payments were removed.
    ///
    /// A pruned id is also dropped from `pay_ids` and from both VASPs' `pidx`
    /// entries, so `update_vasp_status` and `get_payments_by_vasp` never see a
    /// dangling reference to a payment that no longer exists (#162).
    pub fn prune_resolved_payments(
        env: Env,
        caller: Address,
        payment_ids: soroban_sdk::Vec<BytesN<32>>,
    ) -> u32 {
        caller.require_auth();
        Self::require_admin(&env, &caller);

        assert!(
            payment_ids.len() <= MAX_PRUNE_BATCH,
            "payment_ids exceeds MAX_PRUNE_BATCH"
        );

        let mut pruned = 0u32;
        let mut pruned_ids: soroban_sdk::Vec<BytesN<32>> = soroban_sdk::Vec::new(&env);
        for payment_id in payment_ids.iter() {
            let Some(payment) = env
                .storage()
                .persistent()
                .get::<_, PaymentRecord>(&payment_id)
            else {
                continue;
            };
            if payment.status != PaymentStatus::Released
                && payment.status != PaymentStatus::Rejected
                && payment.status != PaymentStatus::Reclaimed
            {
                continue;
            }

            env.storage().persistent().remove(&payment_id);
            Self::remove_from_pay_ids(&env, &payment_id);
            // A pruned id must not linger in the sender/receiver index (#62),
            // otherwise get_payments_by_vasp returns ids get_payment and
            // get_payment_status can no longer resolve (#164).
            Self::remove_from_index(&env, &payment.from_vasp, true, &payment_id);
            Self::remove_from_index(&env, &payment.to_vasp, false, &payment_id);
            pruned_ids.push_back(payment_id.clone());
            pruned += 1;
        }

        if pruned > 0 {
            // An audit signal distinguishing a deliberate prune from lost data
            // (#66, #165). The id list is bounded by `payment_ids`, which the
            // caller already paid to include in this same call, so echoing the
            // subset that was actually pruned adds no new unbounded cost.
            env.events()
                .publish((symbol_short!("pay_prn"),), (caller, pruned_ids));
        }

        pruned
    }

    /// Remove a payment id from a VASP's sender or receiver index (#62, #164).
    ///
    /// The index is stored as fixed-size pages plus a count (#187), so an id
    /// cannot just be spliced out of one page: every later position would
    /// shift and the page arithmetic in `get_payments_by_vasp_page` would no
    /// longer hold. Instead the whole index is read, the id is dropped, and
    /// the pages are rewritten from the start. This runs only from the admin
    /// prune path, so its cost is not on the per-payment hot path.
    fn remove_from_index(env: &Env, vasp: &Address, as_sender: bool, payment_id: &BytesN<32>) {
        let count_key = (symbol_short!("pidxcnt"), vasp.clone(), as_sender);
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);
        if count == 0 {
            return;
        }

        let old_page_count = (count - 1) / PIDX_PAGE_SIZE + 1;
        let mut ids: soroban_sdk::Vec<BytesN<32>> = soroban_sdk::Vec::new(env);
        for page_num in 0..old_page_count {
            let page_key = (symbol_short!("pidxpg"), vasp.clone(), as_sender, page_num);
            if let Some(page) = env
                .storage()
                .persistent()
                .get::<_, soroban_sdk::Vec<BytesN<32>>>(&page_key)
            {
                for id in page.iter() {
                    ids.push_back(id);
                }
            }
        }

        let Some(idx) = ids.first_index_of(payment_id) else {
            return;
        };
        ids.remove(idx);

        for page_num in 0..old_page_count {
            env.storage().persistent().remove(&(
                symbol_short!("pidxpg"),
                vasp.clone(),
                as_sender,
                page_num,
            ));
        }

        let len = ids.len();
        if len == 0 {
            env.storage().persistent().remove(&count_key);
            return;
        }

        let mut page_num: u32 = 0;
        let mut page: soroban_sdk::Vec<BytesN<32>> = soroban_sdk::Vec::new(env);
        for (i, id) in ids.iter().enumerate() {
            page.push_back(id);
            let filled = (i as u32 + 1) % PIDX_PAGE_SIZE == 0;
            if filled || i as u32 + 1 == len {
                let page_key = (symbol_short!("pidxpg"), vasp.clone(), as_sender, page_num);
                env.storage().persistent().set(&page_key, &page);
                env.storage().persistent().extend_ttl(
                    &page_key,
                    LEDGER_TTL_THRESHOLD,
                    LEDGER_TTL_EXTEND,
                );
                page = soroban_sdk::Vec::new(env);
                page_num += 1;
            }
        }

        env.storage().persistent().set(&count_key, &len);
        env.storage()
            .persistent()
            .extend_ttl(&count_key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
    }

    /// Add a payment to a VASP's sender or receiver index (#62).
    ///
    /// Stored as fixed-size pages plus a count (#187), instead of one Vec
    /// that is read and rewritten in full on every payment: this only reads
    /// and rewrites the current (last) page, so the write cost stays flat
    /// instead of growing with the VASP's whole payment history.
    fn index_payment(env: &Env, vasp: &Address, as_sender: bool, payment_id: &BytesN<32>) {
        let count_key = (symbol_short!("pidxcnt"), vasp.clone(), as_sender);
        let count: u32 = env.storage().persistent().get(&count_key).unwrap_or(0);

        let page_num = count / PIDX_PAGE_SIZE;
        let page_key = (symbol_short!("pidxpg"), vasp.clone(), as_sender, page_num);
        let mut page: soroban_sdk::Vec<BytesN<32>> = env
            .storage()
            .persistent()
            .get(&page_key)
            .unwrap_or_else(|| soroban_sdk::Vec::new(env));
        page.push_back(payment_id.clone());
        env.storage().persistent().set(&page_key, &page);
        env.storage()
            .persistent()
            .extend_ttl(&page_key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);

        let new_count = count + 1;
        env.storage().persistent().set(&count_key, &new_count);
        env.storage()
            .persistent()
            .extend_ttl(&count_key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
    }

    /// Drop a payment id from the global `pay_ids` list (#162).
    fn remove_from_pay_ids(env: &Env, payment_id: &BytesN<32>) {
        let key = symbol_short!("pay_ids");
        let ids: soroban_sdk::Vec<BytesN<32>> = env
            .storage()
            .instance()
            .get(&key)
            .unwrap_or_else(|| soroban_sdk::Vec::new(env));
        let mut kept = soroban_sdk::Vec::new(env);
        for id in ids.iter() {
            if &id != payment_id {
                kept.push_back(id);
            }
        }
        env.storage().instance().set(&key, &kept);
    }

    /// Drop a payment id from a VASP's sender or receiver index (#162).
    fn generate_payment_id(env: &Env) -> BytesN<32> {
        // The counter has its own persistent entry, so a payment does not rewrite the
        // instance entry that holds the admin list (#69).
        let counter: u64 = env
            .storage()
            .persistent()
            .get(&symbol_short!("counter"))
            .unwrap_or(0);
        env.storage()
            .persistent()
            .set(&symbol_short!("counter"), &(counter + 1));
        env.storage().persistent().extend_ttl(
            &symbol_short!("counter"),
            LEDGER_TTL_THRESHOLD,
            LEDGER_TTL_EXTEND,
        );

        // Hash the counter with ledger state so IDs are not sequential (#37).
        // Callers find payments through the index, not by guessing IDs.
        let mut seed = soroban_sdk::Bytes::new(env);
        seed.extend_from_slice(&counter.to_be_bytes());
        seed.extend_from_slice(&env.ledger().timestamp().to_be_bytes());
        seed.extend_from_slice(&env.ledger().sequence().to_be_bytes());
        env.crypto().sha256(&seed).into()
    }
}

fn jurisdiction_from_vasp(vasp: &VaspEntry) -> String {
    vasp.jurisdiction.clone()
}

impl ComplyRailContract {
    /// Reject anything that is not a 2-letter uppercase ISO 3166-1 alpha-2
    /// code, so a rule set for e.g. "usa" or "" can never silently fail to
    /// match a VASP's real jurisdiction (#180). `set_threshold` and
    /// `remove_threshold` also accept the "*" wildcard (#52); `register_vasp`
    /// does not, since a VASP's own jurisdiction is never a wildcard.
    fn bump_instance_ttl(env: &Env) {
        env.storage().instance().extend_ttl(LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
    }

    fn bump_index_ttl(env: &Env, vasp: &Address, as_sender: bool) {
        let count_key = (symbol_short!("pidxcnt"), vasp.clone(), as_sender);
        let Some(count) = env.storage().persistent().get::<_, u32>(&count_key) else {
            return;
        };
        env.storage().persistent().extend_ttl(&count_key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
        let page_count = if count == 0 { 0 } else { (count - 1) / PIDX_PAGE_SIZE + 1 };
        for page_num in 0..page_count {
            let page_key = (symbol_short!("pidxpg"), vasp.clone(), as_sender, page_num);
            if env.storage().persistent().has(&page_key) {
                env.storage().persistent().extend_ttl(&page_key, LEDGER_TTL_THRESHOLD, LEDGER_TTL_EXTEND);
            }
        }
    }

    fn validate_jurisdiction(env: &Env, jurisdiction: &String, allow_wildcard: bool) {
        if allow_wildcard && jurisdiction == &String::from_str(env, "*") {
            return;
        }
        assert!(
            jurisdiction.len() == 2,
            "jurisdiction must be a 2-letter ISO 3166-1 alpha-2 code (e.g. \"US\")"
        );
        let mut bytes = [0u8; 2];
        jurisdiction.copy_into_slice(&mut bytes);
        assert!(
            bytes.iter().all(|b| b.is_ascii_uppercase()),
            "jurisdiction must be a 2-letter ISO 3166-1 alpha-2 code (e.g. \"US\")"
        );
    }

    fn is_admin(env: &Env, caller: &Address) -> bool {
        // A keyed lookup instead of a scan of the admin list (#68).
        env.storage()
            .instance()
            .get(&(symbol_short!("admin"), caller.clone()))
            .unwrap_or(false)
    }

    fn require_admin(env: &Env, caller: &Address) {
        assert!(Self::is_admin(env, caller), "unauthorized: not an admin");
    }

    /// Read `min_appr` from storage, defaulting to 1.
    fn get_min_approvals(env: &Env) -> i32 {
        env.storage()
            .instance()
            .get(&symbol_short!("min_appr"))
            .unwrap_or(1i32)
    }

    /// Allocate a new proposal, record the proposer as the first approver, and
    /// return the proposal ID.
    fn create_proposal(env: &Env, proposer: Address, kind: ProposalKind) -> u32 {
        // Ids start at 1, so 0 is never a real proposal id and stays unambiguous
        // as the "executed immediately" sentinel returned by the direct-call
        // entry points and by propose_action when the threshold is 1 (#182).
        let counter: u32 = env
            .storage()
            .instance()
            .get(&symbol_short!("prop_ctr"))
            .unwrap_or(0u32);
        let id = counter + 1;
        let now = env.ledger().timestamp();

        // Reject a second open proposal of the same kind (#185). Existing ids are
        // 1..=counter; a proposal that has executed, or whose approval window has
        // passed, does not count as open.
        for existing_id in 1..=counter {
            let existing: Option<Proposal> = env
                .storage()
                .instance()
                .get(&(symbol_short!("prop"), existing_id));
            if let Some(existing) = existing {
                if existing.kind == kind && !existing.executed && now <= existing.expires_at {
                    panic!("an open proposal of this kind already exists");
                }
            }
        }

        // Opportunistically remove one old, already-executed proposal whose
        // retention window has passed, so storage does not grow forever (#184).
        Self::gc_one_old_proposal(env, counter);

        env.storage()
            .instance()
            .set(&symbol_short!("prop_ctr"), &id);

        let mut approvals = soroban_sdk::Vec::new(env);
        approvals.push_back(proposer.clone());

        let proposal = Proposal {
            kind: kind.clone(),
            approvals,
            executed: false,
            required_approvals: Self::get_min_approvals(env),
            expires_at: now + PROPOSAL_EXPIRY_SECS,
            executed_at: None,
        };

        env.storage()
            .instance()
            .set(&(symbol_short!("prop"), id), &proposal);

        env.events()
            .publish((symbol_short!("prop_new"),), (id, proposer));

        id
    }

    /// Checks exactly one proposal (selected by a rotating cursor) each time a
    /// new proposal is created, and removes it if it has already executed and
    /// its retention window has passed (#184). Soroban has no native
    /// scheduled/cron execution, so this amortizes cleanup across normal
    /// calls instead of guaranteeing immediate removal: a proposal is only
    /// ever inspected when some later proposal is created.
    fn gc_one_old_proposal(env: &Env, existing_count: u32) {
        if existing_count == 0 {
            return;
        }
        let cursor: u32 = env
            .storage()
            .instance()
            .get(&symbol_short!("prop_gc"))
            .unwrap_or(0u32);
        // Ids are 1..=existing_count (#182), so the candidate is never id 0.
        let candidate_id = 1 + cursor % existing_count;
        let key = (symbol_short!("prop"), candidate_id);

        let existing: Option<Proposal> = env.storage().instance().get(&key);
        if let Some(existing) = existing {
            if let Some(executed_at) = existing.executed_at {
                if env.ledger().timestamp() > executed_at + PROPOSAL_RETENTION_SECS {
                    env.storage().instance().remove(&key);
                }
            }
        }

        env.storage()
            .instance()
            .set(&symbol_short!("prop_gc"), &cursor.wrapping_add(1));
    }

    /// Execute the action described by `kind`. Called when approvals reach threshold.
    fn execute_proposal(env: &Env, kind: &ProposalKind) {
        match kind {
            ProposalKind::FreezeRegistry => Self::execute_set_frozen(env, true),
            ProposalKind::UnfreezeRegistry => Self::execute_set_frozen(env, false),
            ProposalKind::SetApprovalThreshold(threshold) => {
                Self::execute_set_threshold(env, *threshold)
            }
        }
    }

    fn execute_set_frozen(env: &Env, frozen: bool) {
        let previous: bool = env
            .storage()
            .instance()
            .get(&symbol_short!("frozen"))
            .unwrap_or(false);
        if previous != frozen {
            env.storage()
                .instance()
                .set(&symbol_short!("frozen"), &frozen);
            env.events().publish((symbol_short!("frozen"),), frozen);
        }
    }

    fn execute_set_threshold(env: &Env, threshold: i32) {
        // Guard applied both here and in propose_action/set_approval_threshold so
        // the proposal path cannot bypass the bounds check (#243).
        assert!(threshold > 0, "threshold must be positive");
        let previous: i32 = env
            .storage()
            .instance()
            .get(&symbol_short!("min_appr"))
            .unwrap_or(1i32);
        if previous != threshold {
            env.storage()
                .instance()
                .set(&symbol_short!("min_appr"), &threshold);
            env.events()
                .publish((symbol_short!("appr_th"),), (previous, threshold));
        }
    }
}
