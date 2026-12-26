# ComplyRail Contracts — Schema and Design Reference

This document describes the on-chain data types, payment identifier format, and the reconciliation between this contract and the complyrail-app dashboard design.

---

## Payment Identifier Format

**Actual format (corrected, #189): `BytesN<32>` is the SHA-256 digest of the internal counter, the ledger timestamp, and the ledger sequence (see `generate_payment_id`, fixed by `#37` so IDs are not guessable/sequential). It is NOT a sequential `u64` counter zero-padded into 32 bytes — that description below was never accurate for the hashed ID format `#37` introduced, and has been corrected here rather than left to mislead a reader.**

| Repository | Historic format | On-chain now |
|---|---|---|
| complyrail-contracts | `BytesN<32>` | `BytesN<32>` (unchanged) |
| complyrail-app | `u64` | See "Extracting a u64" below — not a real counter |

### Extracting a u64 from a BytesN<32> (legacy compatibility only)

The contract exposes a view function:

```
payment_id_to_u64(payment_id: BytesN<32>) -> u64
```

This reads bytes 0–7 as a little-endian `u64`. **This is not the sequential counter value** — since `#37`, payment IDs are SHA-256 hash output, so this decodes truncated hash bytes, not a real counter. The result is deterministic for a given ID (useful as a stable, if non-meaningful, numeric handle) but is not ordered, not guaranteed unique in the way a real counter would be, and cannot be used to infer submission order or payment count.

This function is kept for `complyrail-app` dashboard compatibility (see below) even though its name and original description overstated what it returns (#189). New integrations should use the full `BytesN<32>` as the canonical identifier and should not rely on `payment_id_to_u64`'s output meaning anything beyond "a stable truncated-hash value for this ID."

### Migration for existing payments

No on-chain migration is needed or possible: payment IDs were never a raw counter in bytes 0–7 to begin with (that was a documentation error, not a real prior format) — they have been SHA-256 hash output since `#37`. Off-chain indexes should store the full `BytesN<32>` as the canonical identifier rather than attempting to reconstruct or rely on any numeric ordering from `payment_id_to_u64`'s output.

---

## Reconciled Design (issues #121, #124)

This contract and complyrail-app previously diverged on several points. The table below shows the agreed current state.

| Dimension | complyrail-contracts (this repo) | complyrail-app | Resolved |
|---|---|---|---|
| Payment ID type | `BytesN<32>` (SHA-256 hash, #37) | `u64` | Use `BytesN<32>` on-chain; `payment_id_to_u64` kept only for legacy dashboard compatibility, does not return a real counter (#189) |
| Payment status values | `Pending / Released / Held / Rejected / Reclaimed` | `Pending / Released / Held / Rejected` | `Reclaimed` added in v2.0.0 (#166); dashboard must be updated to match |
| Threshold logic | fail-closed: an explicitly configured threshold below the payment amount auto-releases it (`Released`); at/above that threshold, or with **no** threshold configured at all, the payment stays `Pending` (#227) | fail-closed | Aligned |
| Attestation side | Beneficiary VASP (`to_vasp`) | Originator-side in older draft | This contract uses beneficiary-side; dashboard must be updated to match |
| Escrow | No token transfer on-chain; status-only escrow | Escrowed tokens | Status-only model is current; token escrow is a future enhancement |
| Wildcard rule | Implemented (#52) | Present in older draft | `get_threshold` falls back to the `"*"` jurisdiction when no specific rule exists; `set_threshold` and `remove_threshold` accept `"*"` as a valid jurisdiction |

---

## Key Types

### PaymentRecord

```
PaymentRecord {
    id:                BytesN<32>       -- canonical payment ID (SHA-256 hash, #37; NOT a counter - see "Payment Identifier Format" above)
    from_vasp:         Address
    to_vasp:           Address
    beneficiary:       Address
    asset:             Address
    amount:            i128
    status:            PaymentStatus    -- Pending | Released | Held | Rejected | Reclaimed
    attestation_hash:  Option<BytesN<32>>
    ivms_version:      Option<String>
    created_at:        u64              -- ledger timestamp
    resolved_at:       Option<u64>      -- ledger timestamp; set on release, reject, reclaim, attestation, and auto-release (below-threshold)
    resolution_reason: Option<String>   -- admin-supplied reason for a manual release or rejection (#40)
}
```

`Reclaimed` (added in v2.0.0, #166) is set only by `reclaim_payment`, when the originator pulls back a `Pending` payment after its attestation window passed. It is distinct from `Rejected`, which is set only by an admin via `reject_payment`. Before v2.0.0 a reclaim was stored as `Rejected`; the two cannot be told apart in payments created under v1.0.0.

### VaspEntry

```
VaspEntry {
    address:      Address
    name:         String
    jurisdiction: String              -- ISO 3166-1 alpha-2 (e.g. "US", "GB"); enforced on write (#180)
    public_key:   BytesN<32>
    status:       VaspStatus          -- Active | Suspended | Revoked
    added_at:     u64
    expires_at:   Option<u64>         -- ledger timestamp; None means no expiry
    updated_at:   u64                 -- ledger timestamp of the last change to this registration (#48)
}
```

### Storage TTL and keep-alive policy

Persistent VASP records, payment-index counts, and payment-index pages use ledger-based TTL. Writes extend these entries, `get_vasp` and payment submission refresh VASP records, and payment-index reads refresh the count and pages they depend on. The permissionless entry points `bump_vasp_ttl(vasp)` and `bump_payment_index_ttl(vasp, as_sender)` let an indexer or operator keep idle records alive without admin or VASP authorization. They do not alter `expires_at`, so they cannot renew an expired business registration.

The registration API caps `expiry_days` at 3,650 days (10 years). That business maximum is deliberately documented separately from the 500,000-ledger storage extension window: deployments must arrange periodic reads or permissionless bumps for long-lived, idle registrations and indexes.

### PaymentStatus state machine (#160, #161)

| From | To | Trigger | Notes |
|---|---|---|---|
| `Pending` | `Released` | `submit_attestation` (beneficiary attests before the deadline) | Also set immediately on `submit_payment` when a threshold is configured for the asset and the beneficiary VASP's jurisdiction and the amount is below it; with no threshold configured the payment stays `Pending` (fail-closed). |
| `Pending` | `Held` | `update_vasp_status` moves `from_vasp` or `to_vasp` out of `Active` | Deadline (`created_at + PAYMENT_WINDOW_SECS`) is unaffected. |
| `Pending` | `Rejected` | `reclaim_payment` (sender, after the deadline) or `reject_payment` (admin, any time) | |
| `Pending` | `Released` | `release_payment` (admin, any time) | |
| `Held` | `Pending` | `update_vasp_status` moves the VASP back to `Active`, *and* the original deadline has not yet passed | If the deadline has already passed, the payment stays `Held` — see the next two rows. |
| `Held` | `Rejected` | `reclaim_payment` (sender, after the deadline) or `reject_payment` (admin, any time) | Reclaiming a `Held` payment after the deadline does not require the VASP to reactivate first. |
| `Held` | `Released` | `release_payment` (admin, any time) | |
| `Released` / `Rejected` | *(terminal)* | — | Eligible for `prune_resolved_payments`, which also drops the id from `pay_ids` and from both VASPs' `pidx` entries. |

A `Held` payment can therefore always be resolved: it resumes automatically on reactivation within the window, the sender can reclaim it once the window closes (whether or not the VASP ever reactivates), and an admin can release or reject it at any time regardless of the window.

### ThresholdConfig

Each threshold rule is stored as a separate ledger entry under a tuple key `(symbol "thr", asset: Address, jurisdiction: String)` (#55). There is no single `Map` for all rules — each rule is read and written independently, so updating one rule does not rewrite the others. Amounts are in the asset's smallest unit (stroops for XLM-equivalent assets).

### Jurisdiction code validation (#180)

`register_vasp`, `set_threshold`, and `remove_threshold` all reject a jurisdiction string that is not exactly 2 uppercase ASCII letters (e.g. `"US"`, `"GB"`) — a lowercase or 3-letter code such as `"usa"` or an empty string is rejected before being written or compared, so a threshold rule can never silently fail to match a VASP's real jurisdiction because the two were spelled differently. `set_threshold` and `remove_threshold` additionally accept the literal wildcard `"*"` (see `get_threshold`'s "wildcard rule" above); `register_vasp` does not, since a VASP's own jurisdiction is never a wildcard.

---

## Governance Proposals (`propose_action` / `approve_action`)

`set_registry_frozen`, `set_approval_threshold`, and `propose_action` each return `u32`:

- **`0`** means the action executed immediately, because the approval threshold (`min_appr`) is `1` and the caller's own approval already satisfies it.
- **Any other value** is the numeric id of a newly created `Proposal` awaiting further approvals via `approve_action`.

Proposal ids are sequential starting at **1** (not 0), specifically so they can never collide with the `0` "executed immediately" sentinel above (#182). Before this, the first real proposal had id `0`, the same value returned for immediate execution, and a caller could not tell the two apart from the return value alone.

`propose_action` executes immediately under the same `min_appr == 1` condition as the other two entry points, instead of always creating a proposal (#181): previously, a single-admin deployment calling `propose_action` would record the proposer as the proposal's only approval and never execute it, since `approve_action` rejects that same admin's second vote as `AlreadyApproved` — the action could never run. `propose_action` now checks the threshold itself and, when it is already met by the proposer alone, dispatches straight to the same execution logic the proposal would eventually have run, returning `0` exactly like the other two entry points.

---

## Contract Version

The contract exposes:

```
version() -> &'static str    -- semver string, e.g. "2.0.0"
```

Always record the version returned by this function alongside the contract ID in your deployment log. See DEPLOYMENT.md for the query command.
