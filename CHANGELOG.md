# Changelog

All notable changes to this project are documented here.

## [Unreleased]

### Fixed
- CI smoke job now builds the wasm32v1-none artifact before deploying it, deploys the exact artifact path, and asserts each step's output (admin address, VASP registration, threshold value, payment id).
- The smoke job derives the VASP ed25519 public keys from account strkeys without printing or referencing secret material.
- The smoke job exports the right `SIGNER` identity per step and passes interact.sh its positional arguments in the order it parses.
- The `smoke-test` job dry-runs only actions interact.sh actually supports, with valid placeholder strkeys.
- `deploy.sh` and `interact.sh` now reject unknown flags instead of treating them as positional arguments, and `interact.sh` rejects extra positional arguments and unknown actions, so a misspelled flag such as `--dryrun` fails instead of running the action live (#252).

### Added
- Scheduled payment-id fuzz workflow (`.github/workflows/fuzz.yml`) that runs the fuzz test nightly and uploads failure artifacts (seed, iteration count, failing iteration).
- `interact.sh` accepts a `local` network (quickstart standalone RPC/passphrase) and a new `initialize` action, and prints the payment id on submission.
- Tag-triggered release workflow (`.github/workflows/release.yml`): pushing a `vX.Y.Z` tag builds the WASM twice, fails unless both SHA-256 hashes match, and creates a GitHub release carrying the WASM and `wasm-sha256.txt` with the verified hash in the notes (#254).
- bats behaviour tests (`tests/scripts_test.bats`) for `deploy.sh` and `interact.sh`, covering argument parsing, mainnet gating and dry-run output; they run in the CI lint job alongside shellcheck (#253).
- Tests for `get_payment_status`: status and `resolved_at` after submit, attestation release, admin release and admin reject, plus the unknown-id `None` case (#251).

### Changed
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
