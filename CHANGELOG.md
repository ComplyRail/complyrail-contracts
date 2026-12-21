# Changelog

All notable changes to this project are documented here.

## [Unreleased]

### Fixed
- CI smoke job now builds the wasm32v1-none artifact before deploying it, deploys the exact artifact path, and asserts each step's output (admin address, VASP registration, threshold value, payment id).
- The smoke job derives the VASP ed25519 public keys from account strkeys without printing or referencing secret material.
- The smoke job exports the right `SIGNER` identity per step and passes interact.sh its positional arguments in the order it parses.
- The `smoke-test` job dry-runs only actions interact.sh actually supports, with valid placeholder strkeys.

### Added
- Scheduled payment-id fuzz workflow (`.github/workflows/fuzz.yml`) that runs the fuzz test nightly and uploads failure artifacts (seed, iteration count, failing iteration).
- `interact.sh` accepts a `local` network (quickstart standalone RPC/passphrase) and a new `initialize` action, and prints the payment id on submission.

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
