# Event and Error Schema

This document describes every Soroban event emitted by the ComplyRail contract, its topic, payload fields, and an example. It also lists every panic string the contract uses and what triggers each.

The panic-message table and the set of documented event topics are checked against `src/lib.rs` in CI by `tests/event_schema_check.sh`: adding or changing an `assert!`/`panic!`/`expect()` message, or publishing a new event topic, without updating this file in the same commit fails the build.

---

## Events

Soroban events have a **topic** (a tuple of symbols) and a **data** payload. All topics below use a single `symbol_short!` key, except `vasp_renew`, whose 10-character name cannot fit in a `symbol_short!` (9 characters maximum) and is built with `Symbol::new`. Topics and payloads are encoded in XDR.

### `init`

Emitted when the contract is initialized with its first admin.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("init"),)` | |
| data | `(Address, i32)` | Tuple of (initial admin address, initial approval threshold, always `1`) |

**Example:**
```
topic: ["init"]
data:  (GBXXX..., 1)
```

**Trigger:** `initialize(admin)` — succeeds only on the first call ever; a second call panics with `"already initialized"`.

---

### `adm_add`

Emitted when a new admin is added to the admin list.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("adm_add"),)` | |
| data | `(Address, Address)` | Tuple of (the address added as an admin, the admin caller who added it) |

**Example:**
```
topic: ["adm_add"]
data:  (GBNEW..., GBXXX...)
```

**Trigger:** `add_admin(caller, new_admin)` — succeeds when `caller` is an existing admin, `new_admin` is not already in the list, and the list has fewer than `MAX_ADMINS` (16) entries.

---

### `frozen`

Emitted when the registry freeze flag is actually flipped, either directly (when `min_appr == 1`) or when a freeze/unfreeze proposal reaches its approval threshold and executes.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("frozen"),)` | |
| data | `bool` | The new frozen state (`true` = frozen, `false` = unfrozen) |

**Example:**
```
topic: ["frozen"]
data:  true
```

**Trigger:** `set_registry_frozen(caller, frozen)` executes the change when `min_appr == 1`, otherwise after enough admins approve the resulting proposal. While frozen, `submit_payment` panics with `"registry is frozen"`; resolving payments already in flight is deliberately still allowed.

---

### `appr_th`

Emitted when the minimum-approval threshold changes (immediately when `min_appr == 1`, or via a proposal when `min_appr > 1`). Not emitted when the new threshold equals the previous one.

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
data:  (1, GBXXX...)
```

**Trigger:** `set_registry_frozen` or `set_approval_threshold` when `min_appr > 1`, or an explicit call to `propose_action` when `min_appr > 1`. Proposal IDs start at 1; `0` is reserved as the "executed immediately" return sentinel.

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
data:  (1, GCYYY..., 2)
```

**Trigger:** `approve_action(caller, proposal_id)` when approval count after this vote is still below the threshold snapshot recorded on the proposal.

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
data:  (1, GCYYY...)
```

**Trigger:** `approve_action(caller, proposal_id)` when the approval count meets the proposal's required approvals.

---

### `vasp_reg`

Emitted when a VASP is registered.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("vasp_reg"),)` | |
| data | `(Address, Address)` | Tuple of (the registered VASP's address, the admin caller who registered it) |

**Example:**
```
topic: ["vasp_reg"]
data:  (GCYYY..., GADMIN...)
```

**Trigger:** `register_vasp(caller, vasp, name, jurisdiction, public_key, expiry_days)` — requires `caller` to be an admin, a non-all-zero `public_key`, a valid jurisdiction code, and that `vasp` is neither already registered nor an admin.

---

### `vasp_renew`

Emitted when a VASP registration is renewed.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("vasp_renew"),)` | Built with `Symbol::new`, not `symbol_short!`, because the name is 10 characters |
| data[0] | `Address` | The VASP address whose registration was extended |
| data[1] | `Address` | The caller who triggered the renewal |
| data[2] | `Option<u64>` | The expiry timestamp (Unix seconds) **before** the renewal, or `None` for unlimited registrations |
| data[3] | `Option<u64>` | The expiry timestamp (Unix seconds) **after** the renewal, or `None` for unlimited registrations |

**Example:**
```
topic: ["vasp_renew"]
data:  (GCYYY..., GADMIN..., Some(1_750_000_000), Some(1_750_864_000))
```

**Trigger:** `renew_vasp_registration(caller, vasp, extension_days)` — requires `caller` to authenticate as an admin or as the VASP itself, the VASP entry to exist and be `Active`. The old and new expiry values let an indexer update its state without an extra `get_vasp` call (#16).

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
| data | `(Address, VaspStatus)` | Tuple of (the VASP address whose status was updated, the new status: `Active`, `Suspended`, or `Revoked`) |

**Example:**
```
topic: ["vasp_upd"]
data:  (GCYYY..., Suspended)
```

**Trigger:** `update_vasp_status(caller, vasp, status)` — requires `caller` to be an admin, the entry to exist, and the transition to be legal per `VaspStatus::can_transition_to` (revoking is terminal; repeating the current status is refused). The new status is part of the payload (#50), so consumers need no `get_vasp` lookup. As a side effect, moving the VASP out of `Active` holds its pending payments, and reactivating it restores still-in-window `Held` payments to `Pending`.

---

### `thr_set`

Emitted when a compliance threshold is set.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("thr_set"),)` | |
| data | `(Address, String, i128)` | Tuple of (the asset address the rule applies to, the jurisdiction code the rule applies to, the threshold amount) |

**Example:**
```
topic: ["thr_set"]
data:  (GDZZZ..., "US", 1000000000)
```

**Trigger:** `set_threshold(caller, asset, jurisdiction, amount)` — requires `caller` to be an admin, a non-negative `amount`, and a valid jurisdiction code (or the `*` wildcard). The jurisdiction and amount are part of the payload (#51), so an indexer can rebuild the rule set without extra reads; use `get_threshold(asset, jurisdiction)` to read the live value including wildcard fallback.

---

### `thr_del`

Emitted when a threshold rule is removed.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("thr_del"),)` | |
| data | `(Address, Address, String)` | Tuple of (the asset address the rule applied to, the admin caller who removed it, the jurisdiction code the rule applied to) |

**Example:**
```
topic: ["thr_del"]
data:  (GDZZZ..., GADMIN..., "US")
```

**Trigger:** `remove_threshold(caller, asset, jurisdiction)` — requires `caller` to be an admin, a valid jurisdiction code (or `*`), and a rule that actually exists for that asset and jurisdiction; a missing rule panics with `"threshold not found"` (#54).

---

### `pay_sub`

Emitted when a payment is submitted.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_sub"),)` | |
| data | `(BytesN<32>, Address, Address, Address, Address, i128)` | Tuple of (payment ID, `from_vasp`, `to_vasp`, `beneficiary`, `asset`, `amount`) |

**Example:**
```
topic: ["pay_sub"]
data:  (0100000000000000000000000000000000000000000000000000000000000000, GAFROM..., GBTO..., GBENEF..., GDASSET..., 50000000000)
```

**Trigger:** `submit_payment(from_vasp, to_vasp, beneficiary, asset, amount)`. Both VASPs must be registered and `Active`, neither may be expired, and neither party may be an admin; the registry must not be frozen. The resulting status is fail-closed: `Released` only when a threshold is configured for the payment's asset and the beneficiary VASP's jurisdiction **and** the amount is strictly below it; with no threshold configured the payment is `Pending` and awaits attestation or admin resolution. If the payment is auto-released by this call, a `pay_rel` event (see below) is also emitted in the same transaction (#169).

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

**Trigger:** `submit_attestation(caller_vasp, payment_id, message_hash, ivms_version)`. The caller must be the beneficiary (`to_vasp`) of the payment, the payment must exist and be in `Pending` status, the attestation deadline (`created_at + PAYMENT_WINDOW_SECS`) must not have passed (#34), both VASPs must still be `Active` and unexpired, `message_hash` must not be all-zero bytes, `ivms_version` must be 1 to 16 bytes long, the payment must not already be attested, and the hash must not already cover a different payment (#171). Submitting an attestation releases the payment. The hash and IVMS version are included so an indexer can tell which message was attested without a separate `get_payment` read (#170).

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

**Trigger:** `release_payment(caller, payment_id, reason)` — requires `caller` to be an admin, the payment to be in `Pending` **or** `Held` status (anything else panics with `"payment cannot be released"`), both the beneficiary (`to_vasp`) and the originator (`from_vasp`) to still be `Active` and unexpired at release time (#168), and a non-empty reason of at most 256 bytes (#172). Also emitted by `submit_payment` for an auto-released, below-threshold payment, with `caller` set to `from_vasp` and `reason` set to `"below threshold - auto-released"` (#169), so an indexer watching `pay_rel` for resolution outcomes does not need special-case logic for the auto-release path.

---

### `pay_rej`

Emitted when an admin rejects a payment.

| Field | Type | Description |
|-------|------|-------------|
| topic | `(Symbol("pay_rej"),)` | |
| data | `(BytesN<32>, Address, i128, String)` | Tuple of (payment ID, rejecting admin address, `amount`, reason string) |

**Example:**
```
topic: ["pay_rej"]
data:  ("0100000000000000...", GADMIN..., 50000000000, "VASP failed KYC")
```

**Trigger:** `reject_payment(caller, payment_id, reason)` — requires `caller` to be an admin, a non-empty reason of at most 256 bytes (#172), and the payment to be in any status except `Rejected`, `Released`, or `Reclaimed` (#166). `Pending` **and** `Held` payments can both be rejected: a `Held` payment (its VASP was suspended or revoked) can still be resolved by an admin, so it is not stuck waiting for a reactivation that may never come.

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

**Trigger:** `reclaim_payment(from_vasp, payment_id)` — requires `from_vasp` to authenticate and be the payment's original sender, the payment to be `Pending` or `Held` (#160, so a sender is not stuck behind a VASP that may never reactivate), and the attestation deadline (`created_at + PAYMENT_WINDOW_SECS`) to have passed. The payment's `resolution_reason` is set to `"deadline passed"` (#167), matching the reason-string convention `release_payment`/`reject_payment` already use.

---

## Error Codes

The contract exposes typed errors via `ComplyError` (returned by fallible functions) and `assert!`/`expect` panics for precondition failures.

### Typed errors (`ComplyError`)

| Code | Variant | Returned by | Meaning |
|------|---------|-------------|---------|
| 1 | `VaspNotFound` | `get_vasp` | No entry for the given VASP address |
| 2 | `ProposalNotFound` | `approve_action` | No proposal with the given ID |
| 3 | `AlreadyApproved` | `approve_action` | Caller already voted on this proposal |
| 4 | `ProposalAlreadyExecuted` | `approve_action` | Proposal has already been executed |
| 5 | `ProposalExpired` | `approve_action` | Proposal's 7-day approval window has passed (#184) |

### Panic messages

This table lists every message emitted by an `assert!`, `panic!`, or `expect` in `src/lib.rs`. Where the same message is used at several call sites, all of them are listed in one row.

| Panic message | Function(s) | Trigger condition |
|---|---|---|
| `"already initialized"` | `initialize` | the contract has already been initialized once |
| `"admin already exists"` | `add_admin` | `new_admin` is already in the admin list |
| `"admin list is full"` | `add_admin` | the admin list already holds `MAX_ADMINS` (16) entries |
| `"unauthorized: not an admin"` | `add_admin`, `set_registry_frozen`, `set_approval_threshold`, `propose_action`, `approve_action`, `register_vasp`, `set_vasp_expiry_seconds`, `update_vasp_status`, `set_threshold`, `remove_threshold`, `release_payment`, `reject_payment`, `prune_resolved_payments` | `caller` is not in the admin list |
| `"threshold must be positive"` | `set_approval_threshold` | `threshold <= 0` |
| `"an open proposal of this kind already exists"` | `propose_action`, `set_registry_frozen`, `set_approval_threshold` (all via `create_proposal`) | an unexpired, unexecuted proposal of the same `ProposalKind` is already open (#185) |
| `"public key must not be all zeros"` | `register_vasp` | `public_key` is 32 zero bytes |
| `"jurisdiction must be a 2-letter ISO 3166-1 alpha-2 code (e.g. "US")"` | `register_vasp`, `set_threshold`, `remove_threshold` (all via `validate_jurisdiction`) | the jurisdiction is not exactly 2 uppercase ASCII letters; two separate asserts (length, then case) share this message; `set_threshold`/`remove_threshold` accept the `*` wildcard first |
| `"vasp already registered"` | `register_vasp` | a `VaspEntry` already exists in storage for `vasp` |
| `"an admin cannot be registered as a vasp"` | `register_vasp` | `vasp` is in the admin list |
| `"expiry_days must be positive"` | `register_vasp` | `expiry_days` is `Some(0)` (#177) |
| `"expiry_days exceeds MAX_EXPIRY_DAYS"` | `register_vasp` | `expiry_days` is greater than 3650 (#178) |
| `"expiry overflow"` | `register_vasp`, `renew_vasp_registration` | checked multiplication/addition overflows while computing `expires_at` (emitted by `expect`) |
| `"unauthorized: only admin or the vasp may renew"` | `renew_vasp_registration` | `caller` is neither an admin nor the VASP being renewed |
| `"extension_days must be positive"` | `renew_vasp_registration` | `extension_days == 0` (#245) |
| `"vasp not found"` | `renew_vasp_registration`, `set_vasp_expiry_seconds`, `update_vasp_status` | no entry exists for the given VASP address (emitted by `expect`) |
| `"vasp not active"` | `renew_vasp_registration` | the VASP's status is not `Active` (#173) |
| `"expires_in_seconds must be positive"` | `set_vasp_expiry_seconds` | `expires_in_seconds == 0` (#176) |
| `"expires_in_seconds overflow"` | `set_vasp_expiry_seconds` | `ledger timestamp + expires_in_seconds` overflows `u64` (emitted by `expect`) |
| `"invalid vasp status transition"` | `update_vasp_status` | `VaspStatus::can_transition_to` refuses the requested transition, including repeating the current status |
| `"payment not found"` | `update_vasp_status` (holding/releasing pending payments), `submit_attestation`, `release_payment`, `reject_payment`, `reclaim_payment` | no entry exists for the given payment ID (emitted by `expect`) |
| `"threshold must not be negative"` | `set_threshold` | `amount < 0` |
| `"threshold not found"` | `remove_threshold` | no rule exists for the given asset and jurisdiction (#54) |
| `"from_vasp and to_vasp must differ"` | `submit_payment` | `from_vasp == to_vasp` (#31) |
| `"amount must be positive"` | `submit_payment` | `amount <= 0` |
| `"an admin cannot be a payment party"` | `submit_payment` | `from_vasp` or `to_vasp` is in the admin list |
| `"registry is frozen"` | `submit_payment` | the registry freeze flag is set (#49; resolution of in-flight payments is deliberately still allowed, #186) |
| `"from_vasp not registered"` | `submit_payment`, `release_payment` | `from_vasp` has no entry in storage (emitted by `expect`) |
| `"to_vasp not registered"` | `submit_payment`, `release_payment` | `to_vasp` has no entry in storage (emitted by `expect`) |
| `"from_vasp not active"` | `submit_payment`, `submit_attestation`, `release_payment` | `from_vasp` status is not `Active` |
| `"to_vasp not active"` | `submit_payment`, `submit_attestation`, `release_payment` | `to_vasp` status is not `Active` |
| `"from_vasp registration expired"` | `submit_payment`, `submit_attestation`, `release_payment` | current ledger timestamp ≥ `from_vasp.expires_at` |
| `"to_vasp registration expired"` | `submit_payment`, `submit_attestation`, `release_payment` | current ledger timestamp ≥ `to_vasp.expires_at` |
| `"payment not pending"` | `submit_attestation` | the payment's status is not `Pending` (a `Held` payment must be reactivated first) |
| `"payment deadline has passed"` | `submit_attestation` | current ledger timestamp > `created_at + PAYMENT_WINDOW_SECS` (#34) |
| `"to_vasp not found"` | `submit_attestation` | `to_vasp` entry missing (internal consistency check, emitted by `expect`) |
| `"from_vasp not found"` | `submit_attestation` | `from_vasp` entry missing (internal consistency check, emitted by `expect`) |
| `"only beneficiary vasp can attest"` | `submit_attestation` | `caller_vasp != payment.to_vasp` |
| `"message_hash cannot be empty"` | `submit_attestation` | `message_hash` is 32 zero bytes |
| `"ivms_version must be 1 to 16 bytes"` | `submit_attestation` | `ivms_version` is empty or longer than 16 bytes (#36) |
| `"payment already attested"` | `submit_attestation` | the payment already carries an attestation hash (#35) |
| `"message_hash already used by another payment"` | `submit_attestation` | the same hash is already bound to a different payment ID (#171) |
| `"payment cannot be released"` | `release_payment` | payment status is neither `Pending` nor `Held` (#27) |
| `"reason must not be empty"` | `release_payment`, `reject_payment` | the given reason string is empty (#172) |
| `"reason too long"` | `release_payment`, `reject_payment` | the given reason exceeds `MAX_REASON_LEN` (256) bytes (#40, #172) |
| `"payment already rejected"` | `reject_payment` | payment status is already `Rejected` |
| `"cannot reject released payment"` | `reject_payment` | payment status is `Released` |
| `"payment already reclaimed"` | `reject_payment` | payment status is `Reclaimed` (#166) |
| `"only the sender can reclaim"` | `reclaim_payment` | `from_vasp` is not the payment's original sender |
| `"payment not reclaimable"` | `reclaim_payment` | payment status is neither `Pending` nor `Held` (#160) |
| `"payment deadline has not passed"` | `reclaim_payment` | current ledger timestamp ≤ `created_at + PAYMENT_WINDOW_SECS` |
| `"payment_ids exceeds MAX_PRUNE_BATCH"` | `prune_resolved_payments` | the given ID list is longer than `MAX_PRUNE_BATCH` (100) (#246) |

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

This schema is derived directly from `src/lib.rs`. When adding or changing events or error messages, update the corresponding table in this file in the same commit. CI enforces both directions of that discipline via `tests/event_schema_check.sh`:

- every `assert!`/`panic!`/`expect` message in `src/lib.rs` must have a row in the panic table above, and every row must correspond to a message the code still emits;
- every event topic published by `src/lib.rs` must have a section above, and every section must correspond to a topic the code still publishes.
