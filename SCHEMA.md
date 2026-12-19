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
| Payment status values | `Pending / Released / Held / Rejected` | `Pending / Released / Held / Rejected` | Aligned |
| Threshold logic | fail-closed: amount ≥ threshold → `Pending` | fail-closed | Aligned |
| Attestation side | Beneficiary VASP (`to_vasp`) | Originator-side in older draft | This contract uses beneficiary-side; dashboard must be updated to match |
| Escrow | No token transfer on-chain; status-only escrow | Escrowed tokens | Status-only model is current; token escrow is a future enhancement |
| Wildcard rule | Not implemented | Present in older draft | Not yet implemented here; open for a follow-up issue |

---

## Key Types

### PaymentRecord

```
PaymentRecord {
    id:               BytesN<32>       -- canonical payment ID (SHA-256 hash, #37; NOT a counter - see "Payment Identifier Format" above)
    from_vasp:        Address
    to_vasp:          Address
    beneficiary:      Address
    asset:            Address
    amount:           i128
    status:           PaymentStatus    -- Pending | Released | Held | Rejected
    attestation_hash: Option<BytesN<32>>
    ivms_version:     Option<String>
    created_at:       u64              -- ledger timestamp
    resolved_at:      Option<u64>      -- ledger timestamp, set on release/reject
}
```

### VaspEntry

```
VaspEntry {
    address:     Address
    name:        String
    jurisdiction: String              -- ISO 3166-1 alpha-2 (e.g. "US", "GB")
    public_key:  BytesN<32>
    status:      VaspStatus           -- Active | Suspended | Revoked
    added_at:    u64
    expires_at:  Option<u64>          -- ledger timestamp; None means no expiry
}
```

### ThresholdConfig

Thresholds are stored in a `Map<String, i128>` keyed by `"<asset_address>:<jurisdiction>"`. Amounts are in the asset's smallest unit (stroops for XLM-equivalent assets).

---

## Contract Version

The contract exposes:

```
version() -> &'static str    -- semver string, e.g. "1.0.0"
```

Always record the version returned by this function alongside the contract ID in your deployment log. See DEPLOYMENT.md for the query command.
