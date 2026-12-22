# Changelog

All notable changes to this project are documented here.

## [Unreleased]

### Added
- `deploy.sh` now records `rpcUrl` and `networkPassphrase` in `deployments/<network>.json`, so a deployment record can be checked against the network it was actually made on (#279). `deployments/testnet.json` carries the two new (empty) fields.

## [v2.0.0]

### Fixed
- `EVENT_SCHEMA.md`'s `pay_sub` trigger now matches the code and README: with no threshold configured the payment stays `Pending` (fail-closed); only an explicitly configured threshold below the payment amount auto-releases it (#227). `SCHEMA.md`'s reconciled threshold row states the same rule explicitly.
- Corrected `EVENT_SCHEMA.md`'s payload/trigger entries for `adm_add`, `vasp_reg`, `vasp_upd`, `thr_set`, `pay_sub`, `att_sub`, `pay_rel`, and `pay_rej` to match what `src/lib.rs` actually publishes, and documented the previously missing `init`, `frozen`, and `thr_del` events (#228, #229).
- Regenerated `EVENT_SCHEMA.md`'s panic-message table from `src/lib.rs`: it now contains every `assert!`/`panic!`/`expect` message the contract emits (including the 16+ previously missing rows) and no longer lists messages the code does not emit (`"payment already released"`, `"vasp not found"` on `submit_attestation`) (#230).
- `README.md`'s threshold-jurisdiction section now states the rule the code implements (the beneficiary VASP's jurisdiction), and its "partial event coverage" limitation entry has been replaced with a pointer to the now-complete, CI-checked `EVENT_SCHEMA.md`.
- Fixed a misleading comment in `src/tests.rs`: a payment submitted with no threshold configured stays `Pending` (fail-closed), and the test now asserts that status instead of only the amount (#227).
- CI smoke job now builds the wasm32v1-none artifact before deploying it, deploys the exact artifact path, and asserts each step's output (admin address, VASP registration, threshold value, payment id).
- The smoke job derives the VASP ed25519 public keys from account strkeys without printing or referencing secret material.
- The smoke job exports the right `SIGNER` identity per step and passes interact.sh its positional arguments in the order it parses.
- The `smoke-test` job dry-runs only actions interact.sh actually supports, with valid placeholder strkeys.
- `deploy.sh` and `interact.sh` now reject unknown flags instead of treating them as positional arguments, and `interact.sh` rejects extra positional arguments and unknown actions, so a misspelled flag such as `--dryrun` fails instead of running the action live (#252).

### Added
- CI job `event-schema` running `tests/event_schema_check.sh`, which compares `src/lib.rs` with `EVENT_SCHEMA.md` in both directions for panic messages and event topics, so the schema can no longer drift from the code (#228, #229, #230).
- Event payload-shape tests in `src/tests.rs` for `init`, `adm_add`, `frozen`, `vasp_reg`, `vasp_upd`, `thr_set`, `thr_del`, `pay_sub`, `pay_rel`, `pay_rej` (including the Held-payment reject path), complementing the existing `att_sub`, `vasp_renew`, `vasp_exp`, `pay_rec`, `pay_prn`, and auto-release `pay_rel` payload tests (#228, #229).
- Scheduled payment-id fuzz workflow (`.github/workflows/fuzz.yml`) that runs the fuzz test nightly and uploads failure artifacts (seed, iteration count, failing iteration).
- `interact.sh` accepts a `local` network (quickstart standalone RPC/passphrase) and a new `initialize` action, and prints the payment id on submission.
- Tag-triggered release workflow (`.github/workflows/release.yml`): pushing a `vX.Y.Z` tag builds the WASM twice, fails unless both SHA-256 hashes match, and creates a GitHub release carrying the WASM and `wasm-sha256.txt` with the verified hash in the notes (#254).
- bats behaviour tests (`tests/scripts_test.bats`) for `deploy.sh` and `interact.sh`, covering argument parsing, mainnet gating and dry-run output; they run in the CI lint job alongside shellcheck (#253).
- Tests for `get_payment_status`: status and `resolved_at` after submit, attestation release, admin release and admin reject, plus the unknown-id `None` case (#251).

### Changed
- Every CI job in `ci.yml` and the nightly fuzz job now set an explicit `timeout-minutes`, so a job that hangs on a container or the network fails in bounded time instead of consuming the default six-hour runner allocation (#256).
- The two smoke jobs are now documented as deliberately distinct, both inline in `ci.yml` and in the README: `smoke` is the authoritative end-to-end contract job on a local network, while `smoke-test` validates the operational scripts' dry-run plumbing against the pinned quickstart container (#255).
- `index_payment`'s per-VASP payment index is now stored in fixed-size pages plus a count, instead of one Vec that was read and rewritten in full on every payment (#187). `get_payments_by_vasp` keeps its exact prior signature and behavior.
- **Breaking:** `get_payments_by_vasp_page`'s return type changed from `Vec<BytesN<32>>` to `(Vec<BytesN<32>>, Option<u32>)`, the second element being the cursor to pass as `start` for the next page, or `None` once there is nothing left. `limit` is now clamped to a maximum regardless of what the caller requests (#188).

### Fixed
- Corrected `SCHEMA.md`'s and `payment_id_to_u64`'s documentation: payment IDs have been a SHA-256 hash since `#37`, not a sequential counter zero-padded into bytes 0–7 as previously (incorrectly) documented. `payment_id_to_u64` is unchanged in behavior and kept for `complyrail-app` dashboard compatibility, but its result is now documented honestly as a truncated hash value, not a real counter (#189).

## [v0.2.0] — Phase 2

**Commit:** `a776cae`

### Added
- Attestation submission (`submit_attestation`): the beneficiary VASP submits an IVMS101 message hash to release a pending payment.
- Payment management: admins can manually release (`release_payment`) or reject (`reject_payment`) a payment with a reason string.
- Payment analytics: `get_payment_count` and `get_payments_by_vasp` for querying the payment ledger.
- VASP expiration: `register_vasp` accepts an optional `expiry_days` parameter; `renew_vasp_registration` extends it.
- Approval threshold setting (`set_approval_threshold`) stored on-chain and emitted as an event.

### Changed
- `submit_payment` now evaluates the per-asset/per-jurisdiction threshold and sets initial status to `Released` (below threshold) or `Pending` (at or above threshold).

## [v0.1.0] — Phase 1

**Commit:** `cdb8d04`

### Added
- VASP registry: `register_vasp`, `update_vasp_status`, `get_vasp`.
- Multi-admin list: `initialize`, `add_admin`, `get_admins`.
- Compliance thresholds: `set_threshold`, `get_threshold`.
- Initial `submit_payment` function (threshold evaluation not yet wired).
- Core data types: `VaspEntry`, `VaspStatus`, `PaymentRecord`, `PaymentStatus`.
