# Event and Error Schema

This document describes every Soroban event emitted by the ComplyRail contract, its topic, payload fields, and an example. It also lists the panic strings the contract uses and what triggers each.

---

## Events

Soroban events have a **topic** (a tuple of symbols) and a **data** payload. All topics below use a single `symbol_short!` key. Topics and payloads are encoded in XDR.

### `adm_add`

Emitted when a new admin is added to the admin list.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("adm_add"),)` | |
| data | `Address` | The address that was added as an admin |

**Example:**
```
topic: ["adm_add"]
data:  GBXXX...  (the new admin's Stellar address)
```

**Trigger:** `add_admin(caller, new_admin)` — succeeds when `caller` is an existing admin and `new_admin` is not already in the list.

---

### `appr_th`

Emitted when the minimum-approval threshold is updated (immediately when `min_appr == 1`, or via a proposal when `min_appr > 1`).

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("appr_th"),)` | |
| data | `(i32, i32)` | Tuple of (previous threshold, new threshold) |

**Example:**
```
topic: ["appr_th"]
data:  (1, 2)
```

**Trigger:** `set_approval_threshold(caller, threshold)` executes this event when the action takes effect (immediately or after enough proposal approvals).

---

### `prop_new`

Emitted when a new multi-admin proposal is created.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("prop_new"),)` | |
| data | `(u32, Address)` | Tuple of (proposal ID, proposer address) |

**Example:**
```
topic: ["prop_new"]
data:  (0, GBXXX...)
```

**Trigger:** `set_registry_frozen` or `set_approval_threshold` when `min_appr > 1`, or an explicit call to `propose_action`.

---

### `prop_apr`

Emitted when an admin adds an approval to a proposal that has not yet reached threshold.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("prop_apr"),)` | |
| data | `(u32, Address, u32)` | Tuple of (proposal ID, approver address, current approval count) |

**Example:**
```
topic: ["prop_apr"]
data:  (0, GCYYY..., 2)
```

**Trigger:** `approve_action(caller, proposal_id)` when approval count after this vote is still below `min_appr`.

---

### `prop_exe`

Emitted when a proposal reaches the approval threshold and executes.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("prop_exe"),)` | |
| data | `(u32, Address)` | Tuple of (proposal ID, final approver address) |

**Example:**
```
topic: ["prop_exe"]
data:  (0, GCYYY...)
```

**Trigger:** `approve_action(caller, proposal_id)` when the approval count meets `min_appr`.

---

### `vasp_reg`

Emitted when a VASP is registered.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("vasp_reg"),)` | |
| data | `Address` | The VASP address that was registered |

**Example:**
```
topic: ["vasp_reg"]
data:  GCYYY...  (the registered VASP's Stellar address)
```

**Trigger:** `register_vasp(caller, vasp, name, jurisdiction, public_key, expiry_days)` — requires `caller` to be an admin.

---

### `vasp_renew`

Emitted when a VASP registration is renewed.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("vasp_renew"),)` | |
| data[0] | `Address` | The VASP address whose registration was extended |
| data[1] | `Address` | The caller who triggered the renewal |
| data[2] | `Option<u64>` | The expiry timestamp (Unix seconds) **before** the renewal, or `None` for unlimited registrations |
| data[3] | `Option<u64>` | The expiry timestamp (Unix seconds) **after** the renewal, or `None` for unlimited registrations |

**Example:**
```
topic: ["vasp_renew"]
data:  (GCYYY..., GADMIN..., Some(1_750_000_000), Some(1_750_864_000))
```

**Trigger:** `renew_vasp_registration(caller, vasp, extension_days)` — requires `caller` to authenticate. The VASP entry must already exist. The old and new expiry values let an indexer update its state without an extra `get_vasp` call (#16).

---

### `vasp_exp`

Emitted when a VASP's expiry is set directly to a given number of seconds from now.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("vasp_exp"),)` | |
| data[0] | `Address` | The VASP address whose expiry was set |
| data[1] | `Option<u64>` | The expiry timestamp (Unix seconds) **before** the call, or `None` for a previously-unlimited registration |
| data[2] | `u64` | The expiry timestamp (Unix seconds) **after** the call |

**Example:**
```
topic: ["vasp_exp"]
data:  (GCYYY..., None, 1_750_864_000)
```

**Trigger:** `set_vasp_expiry_seconds(caller, vasp, expires_in_seconds)` — requires `caller` to be an admin. The VASP entry must already exist. `expires_in_seconds` must be positive and must not overflow the ledger timestamp when added to it (#176). The old and new expiry values let an indexer update its state without an extra `get_vasp` call (#175), matching `vasp_renew`'s convention (#16).

---

### `vasp_upd`

Emitted when a VASP's status is changed.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("vasp_upd"),)` | |
| data | `Address` | The VASP address whose status was updated |

**Example:**
```
topic: ["vasp_upd"]
data:  GCYYY...
```

**Trigger:** `update_vasp_status(caller, vasp, status)` — requires `caller` to be an admin. The new status is not included in the event payload; fetch the VASP entry with `get_vasp` to read the current status.

---

### `thr_set`

Emitted when a compliance threshold is set.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("thr_set"),)` | |
| data | `Address` | The asset address the threshold applies to |

**Example:**
```
topic: ["thr_set"]
data:  GDZZZ...  (the asset contract address)
```

**Trigger:** `set_threshold(caller, asset, jurisdiction, amount)` — requires `caller` to be an admin. The jurisdiction and amount are not included in the event payload; use `get_threshold(asset, jurisdiction)` to retrieve the current value.

---

### `pay_sub`

Emitted when a payment is submitted.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_sub"),)` | |
| data | `(BytesN<32>, Address, Address, Address, i128)` | Tuple of (payment ID, `from_vasp`, `to_vasp`, `asset`, `amount`) |

**Example:**
```
topic: ["pay_sub"]
data:  (0000000000000000000000000000000000000000000000000000000000000000, GAFROM..., GBTO..., GDASSET..., 50000000000)
```

**Trigger:** `submit_payment(from_vasp, to_vasp, beneficiary, asset, amount)`. Both VASPs must be registered and `Active`, and neither may be expired. The resulting status is `Released` if no threshold is configured or the amount is below the threshold; otherwise `Pending`. If the payment is auto-released by this call, a `pay_rel` event (see below) is also emitted in the same transaction (#169).

---

### `att_sub`

Emitted when an IVMS101 attestation hash is submitted for a pending payment.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("att_sub"),)` | |
| data | `(BytesN<32>, Address, BytesN<32>, String)` | Tuple of (payment ID, `caller_vasp`, `message_hash`, `ivms_version`) |

**Example:**
```
topic: ["att_sub"]
data:  (0100000000000000000000000000000000000000000000000000000000000000, GBTO..., <32-byte hash>, "1.0")
```

**Trigger:** `submit_attestation(caller_vasp, payment_id, message_hash, ivms_version)`. The caller must be the beneficiary (`to_vasp`) of the payment, the payment must be in `Pending` status, and `message_hash` must not be all-zero bytes. The hash and IVMS version are included so an indexer can tell which message was attested without a separate `get_payment` read (#170).

---

### `pay_rel`

Emitted when a payment is released, either manually by an admin or automatically by `submit_payment` because the amount was below the configured threshold.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_rel"),)` | |
| data | `(BytesN<32>, Address, i128, String)` | Tuple of (payment ID, releasing caller address, `amount`, reason string) |

**Example:**
```
topic: ["pay_rel"]
data:  ("0100000000000000...", GADMIN..., 50000000000, "compliance review passed")
```

**Trigger:** `release_payment(caller, payment_id, reason)` — requires `caller` to be an admin, and requires both the beneficiary (`to_vasp`) and the originator (`from_vasp`) to still be `Active` and unexpired at release time (#168 — `from_vasp` was not previously checked). The payment must be `Pending` or `Held`. Also emitted by `submit_payment` for an auto-released, below-threshold payment, with `caller` set to `from_vasp` and `reason` set to `"below threshold - auto-released"` (#169), so an indexer watching `pay_rel` for resolution outcomes does not need special-case logic for the auto-release path.

---

### `pay_rej`

Emitted when an admin rejects a payment.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_rej"),)` | |
| data | `(BytesN<32>, Address, i128, String)` | Tuple of (payment ID, admin address, `amount`, reason string) |

**Example:**
```
topic: ["pay_rej"]
data:  ("0100000000000000...", GADMIN..., 50000000000, "VASP failed KYC")
```

**Trigger:** `reject_payment(caller, payment_id, reason)` — requires `caller` to be an admin. The payment must not already be `Rejected`, `Released`, or `Reclaimed` (#166).

---

### `pay_prn`

Emitted when `prune_resolved_payments` removes at least one payment record. Not emitted if no payment in the call was eligible for pruning.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_prn"),)` | |
| data | `(Address, Vec<BytesN<32>>)` | Tuple of (admin who pruned, the ids actually removed) |

**Example:**
```
topic: ["pay_prn"]
data:  (GADMIN..., [0100000000000000..., 0200000000000000...])
```

**Trigger:** `prune_resolved_payments(caller, payment_ids)` — requires `caller` to be an admin. Only `Released`, `Rejected`, or `Reclaimed` (#166) payments among the ids given are removed; the event lists only the subset that was actually pruned, not every id the admin listed (#165). The list is bounded by `payment_ids`, which the caller already pays to include in the call itself, so this does not add an unbounded-size event.

---

### `pay_rec`

Emitted when a sender reclaims a payment whose attestation window has passed without the beneficiary attesting.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_rec"),)` | |
| data | `(BytesN<32>, Address, i128)` | Tuple of (payment ID, `from_vasp`, `amount`) |

**Example:**
```
topic: ["pay_rec"]
data:  ("0100000000000000...", GAFROM..., 50000000000)
```

**Trigger:** `reclaim_payment(from_vasp, payment_id)` — requires `from_vasp` to be the payment's original sender, the payment to be `Pending`, and the attestation deadline (`created_at + PAYMENT_WINDOW_SECS`) to have passed. The payment's `resolution_reason` is set to `"deadline passed"` (#167), matching the reason-string convention `release_payment`/`reject_payment` already use.

---

## Error Codes

The contract exposes typed errors via `ComplyError` (returned by fallible functions) and `assert!` panics for precondition failures.

### Typed errors (`ComplyError`)

| Code | Variant | Returned by | Meaning |
|------|---------|-------------|---------|
| 1 | `VaspNotFound` | `get_vasp` | No entry for the given VASP address |
| 2 | `ProposalNotFound` | `approve_action` | No proposal with the given ID |
| 3 | `AlreadyApproved` | `approve_action` | Caller already voted on this proposal |
| 4 | `ProposalAlreadyExecuted` | `approve_action` | Proposal has already been executed |
| 5 | `ProposalExpired` | `approve_action` | Proposal's 7-day approval window has passed (#184) |

### Panic messages

| Panic message | Function | Trigger condition |
|---|---|---|
| `"admin already exists"` | `add_admin` | `new_admin` is already in the admin list |
| `"threshold must be positive"` | `set_approval_threshold` | `threshold <= 0` |
| `"an open proposal of this kind already exists"` | `propose_action`, `set_registry_frozen`, `set_approval_threshold` | An unexpired, unexecuted proposal of the same `ProposalKind` is already open (#185) |
| `"vasp not found"` | `renew_vasp_registration`, `update_vasp_status`, `submit_attestation` | No entry exists for the given VASP address |
| `"from_vasp not registered"` | `submit_payment` | `from_vasp` has no entry in storage |
| `"to_vasp not registered"` | `submit_payment` | `to_vasp` has no entry in storage |
| `"from_vasp not active"` | `submit_payment` | `from_vasp` status is not `Active` |
| `"to_vasp not active"` | `submit_payment` | `to_vasp` status is not `Active` |
| `"from_vasp registration expired"` | `submit_payment` | Current ledger timestamp ≥ `from_vasp.expires_at` |
| `"to_vasp registration expired"` | `submit_payment` | Current ledger timestamp ≥ `to_vasp.expires_at` |
| `"payment not found"` | `submit_attestation`, `release_payment`, `reject_payment` | No entry exists for the given payment ID |
| `"payment not pending"` | `submit_attestation` | Payment status is not `Pending` |
| `"to_vasp not found"` | `submit_attestation` | `to_vasp` entry missing (internal consistency check) |
| `"from_vasp not found"` | `submit_attestation` | `from_vasp` entry missing (internal consistency check) |
| `"to_vasp not active"` | `submit_attestation` | `to_vasp` status is not `Active` |
| `"from_vasp not active"` | `submit_attestation` | `from_vasp` status is not `Active` |
| `"only beneficiary vasp can attest"` | `submit_attestation` | `caller_vasp != payment.to_vasp` |
| `"message_hash cannot be empty"` | `submit_attestation` | `message_hash` is 32 zero bytes |
| `"payment cannot be released"` | `release_payment` | Payment status is not `Pending` or `Held` |
| `"to_vasp not active"` | `release_payment` | Beneficiary VASP status is not `Active` |
| `"to_vasp registration expired"` | `release_payment` | Current ledger timestamp ≥ beneficiary VASP's `expires_at` |
| `"from_vasp not active"` | `release_payment` | Originating VASP status is not `Active` (#168) |
| `"from_vasp registration expired"` | `release_payment` | Current ledger timestamp ≥ originating VASP's `expires_at` (#168) |
| `"payment already rejected"` | `reject_payment` | Payment status is already `Rejected` |
| `"cannot reject released payment"` | `reject_payment` | Payment status is `Released` |
| `"payment already reclaimed"` | `reject_payment` | Payment status is `Reclaimed` (#166) |
| `"only the sender can reclaim"` | `reclaim_payment` | Caller is not the payment's `from_vasp` |
| `"payment not pending"` | `reclaim_payment` | Payment status is not `Pending` |
| `"payment deadline has not passed"` | `reclaim_payment` | Current ledger timestamp ≤ `created_at + PAYMENT_WINDOW_SECS` |
| `"unauthorized: not an admin"` | any admin-gated function | `caller` is not in the admin list |

---

## Payment ID Format

Payment IDs are `BytesN<32>`. Each ID is the SHA-256 digest of the internal
submission counter, the ledger timestamp, and the ledger sequence number at
the time of submission (see `generate_payment_id` in `src/lib.rs`). IDs are
therefore non-sequential and not guessable from the counter alone. Integrators
must look up payment IDs through the on-chain indexes (`get_payments_by_vasp`,
`get_payments_by_vasp_page`) rather than attempting to derive them from any
counter value.

---

## Keeping This Document Current

This schema is derived directly from `src/lib.rs`. When adding or changing events or error messages, update the corresponding table in this file in the same commit.
