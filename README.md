# complyrail-contracts

Soroban smart contracts enforcing FATF Travel Rule compliance at settlement: threshold-gated payment flow with an on-chain VASP registry and attestation recording for Stellar anchors.

## Overview

ComplyRail implements an on-chain compliance layer for Stellar VASPs. Payments above a configurable per-asset, per-jurisdiction threshold are held in a `Pending` state until the beneficiary VASP submits an attestation hash — a hash of an off-chain IVMS101 compliance message. Admins can also manually release or reject pending payments.

The contract records state on the Stellar ledger and emits events for each state change. It does **not** move or custody funds; fund settlement is handled by the calling application.

Payments are fail-closed: when no threshold is configured for the payment's asset and beneficiary VASP jurisdiction, the payment remains pending and requires an attestation from the beneficiary VASP. Only payments below an explicitly configured threshold are released automatically.

Threshold jurisdiction: the threshold is looked up by the **beneficiary (receiving) VASP's jurisdiction**, not the originator's. A rule set for jurisdiction `*` applies where no rule exists for that jurisdiction (#23).

## Features

- **VASP Registry** — Register VASPs with jurisdiction, public key, and optional expiry. A registration's `expiry_days` must be positive and at most `MAX_EXPIRY_DAYS` (3650 days / 10 years) — zero is rejected outright, since it would make the VASP ineligible for any payment from the moment it is registered, and there is no upper bound otherwise (#177, #178). Admins can suspend or revoke entries.
- **Compliance Thresholds** — Configurable per-asset, per-jurisdiction amount thresholds.
- **Threshold-gated Payments** — Payments at or above threshold enter `Pending` state; payments below are immediately `Released`.
- **Attestation Recording** — The beneficiary VASP submits an IVMS101 message hash to transition a payment from `Pending` to `Released`.
- **Admin Controls** — An admin list with a configurable multi-admin approval threshold. When `min_appr > 1`, sensitive governance operations (freeze/unfreeze registry, change approval threshold) require that many admin approvals before they execute. Routine per-payment operations (release, reject, register VASP) remain single-admin.
- **Event Emission** — Each state-changing call emits a Soroban event (see [EVENT\_SCHEMA.md](EVENT_SCHEMA.md)).

### Persistent storage TTL policy

Soroban persistent entries have a ledger-based TTL that is separate from a VASP registration's business expiry. VASP records and payment-index pages are extended on writes, on the read paths used by payment submission, and when their public getters are called. Indexers and operators can also call `bump_vasp_ttl(vasp)` and `bump_payment_index_ttl(vasp, as_sender)` without authentication; these calls only refresh storage liveness and never renew a registration or change contract state.

The current storage extension window is 500,000 ledgers after a record approaches its 100,000-ledger threshold. This is intentionally not treated as a substitute for registration renewal: the maximum permitted registration expiry is 3,650 days (10 years), and callers must periodically read or bump active VASPs and their indexes often enough to remain within the network's ledger TTL policy. A registration's `expires_at` remains authoritative for payment eligibility.

## Current Limitations

- **No fund escrow** — The contract records payment intent and compliance state; it does not hold or move tokens. Actual fund movement must be implemented by the caller.
- **Admin list, not full multi-sig** — `add_admin` maintains a list of authorised addresses. Sensitive governance operations (registry freeze/unfreeze and approval-threshold changes) go through a proposal-and-approval flow governed by `min_appr`. Routine per-payment operations (release, reject, register VASP, set threshold) still require only a single admin.
- **Event coverage is documented, not partial** — every state-changing call publishes an event with a typed payload (`adm_add`, `vasp_reg`, `vasp_upd`, `thr_set`, `pay_sub`, `att_sub`, `pay_rel`, `pay_rej`, `pay_rec`, `pay_prn`, and the governance events). `EVENT_SCHEMA.md` is the authoritative topic/payload table, and CI fails if it drifts from what `src/lib.rs` emits.
- **`get_payments_by_vasp` reads the full index** — the per-VASP index is stored in fixed-size pages (#187) so writing a new payment only touches the current page, but reading the complete list still touches every page for that VASP. Use `get_payments_by_vasp_page` (capped at a maximum page size, with a cursor for the next page, #188) to read the index incrementally instead.

## Deployments

The canonical record of the live testnet deployment is
[`deployments/testnet.json`](deployments/testnet.json). It contains the deployed
contract ID, the admin address, the WASM hash, the commit that produced the
build, and the RPC URL (`rpcUrl`) and network passphrase (`networkPassphrase`)
the deployment actually used, so the record can be checked against its network. `deploy.sh` writes this file on every deployment, so it should always
reflect the current testnet contract. Do not edit it by hand.

## Code Owners

Ownership of security-sensitive paths is declared in
[`.github/CODEOWNERS`](.github/CODEOWNERS):

- `src/` — the contract source
- `deploy.sh`, `interact.sh` — deployment and administration scripts
- `.github/` — CI/CD workflows and repository configuration

Changes to these paths require review from a code owner. This is enforced by
branch protection on `main`: **Require review from Code Owners** must be enabled
alongside the required status checks. Repository administrators should verify
this setting after any change to branch protection rules.

## SDK Version Policy

A change to the Stellar/Soroban SDK version can alter contract behaviour, so CI
prints the resolved SDK version and fails the job when the SDK entry in the lock
file changes without a matching commit message.

To intentionally bump the SDK, include the marker `[sdk-bump]` in the commit
message that updates the lock file. Any SDK lock entry change without that
marker fails the build. The check runs on pull requests (base against head) and
on every push to `main` (the commit before the push against the pushed commit),
so a direct push that bypasses branch protection is checked as well.

## Toolchain

Builds are pinned so the same commit always produces the same WASM:

| Component | Version |
|-----------|---------|
| Rust | 1.85.0 |
| Stellar CLI | 22.8.1 |
| soroban-sdk | 22.0.8 |
| WASM target | `wasm32v1-none` |

Build output: `target/wasm32v1-none/release/complyrail_contracts.wasm`

## Release Profile

The `[profile.release]` section in `Cargo.toml` is tuned for the deployed WASM artifact:

- **Optimized**: `lto = true` and `codegen-units = 1` produce a smaller, faster binary at the cost of longer build times.
- **Small**: `strip = true` removes debug symbols to keep the deployed WASM within size limits.
- **Deterministic**: fixed optimization settings ensure reproducible builds.
- **Overflow checks enabled**: `overflow-checks = true` keeps arithmetic overflow panics in release builds, so unexpected overflows fail loudly rather than silently wrapping.

> **Warning:** Changing any of these settings alters the compiled WASM artifact (size, performance, and behavior). Any such change should be reviewed and documented, since it affects what is deployed on-chain.

## Reproducible Builds

Anyone can rebuild the deployed WASM from source and verify that its SHA-256 hash matches the one published for a release. This lets users confirm that the on-chain code corresponds exactly to the source in this repository.

### Build procedure

Run the following from the repository root:

```sh
# 1. Install the WASM target (once per toolchain)
rustup target add wasm32v1-none

# 2. Build the contract for the WASM target
cargo build --release --target wasm32v1-none --locked

# 3. Compute the SHA-256 hash of the resulting WASM
sha256sum target/wasm32v1-none/release/complyrail_contracts.wasm
```

The `--locked` flag ensures the build uses exactly the dependency versions recorded in `Cargo.lock`. `Cargo.lock` is committed to this repository specifically to pin dependencies, so a build from the same commit resolves the same crate versions.

### Verification in CI and release notes

CI builds the contract **twice** from the same commit and compares the SHA-256 of the two resulting WASM artifacts. If the hashes differ, the build is not reproducible and CI fails, so you can compare the hash published for a release against the hash you compute locally with the procedure above. If the hashes match, the deployed WASM was built from the published source.

### Release publishing

The verified SHA-256 is published automatically by `.github/workflows/release.yml`. Pushing a version tag (`vX.Y.Z`, optionally with a pre-release suffix such as `v1.2.0-rc1`) triggers a workflow that builds the WASM twice from that exact commit, fails unless the two SHA-256 hashes match, and then creates a GitHub release for the tag with two attachments: the WASM artifact itself (`complyrail_contracts.wasm`) and `wasm-sha256.txt`, its SHA-256 checksum file. The release notes reproduce the hash in a table together with the commit and the WASM size.

The workflow refuses to create a release for a tag that is not valid semver, and refuses to overwrite a release that already exists, so publishing a hash is never a manual step and never silently replaces a published one. To cut a release:

```sh
git tag -a v1.2.3 -m "ComplyRail Contracts 1.2.3"
git push origin v1.2.3
```


## Release Process

Releases are published by maintainers with write access only, from a green merge commit on `main`, and require a second maintainer to independently rebuild the tagged commit and confirm the published WASM SHA-256 before the release goes out. The full procedure — who may publish, which approvals are required, how tags are protected, and how to verify the source-to-on-chain hash chain — is documented in [`docs/RELEASE.md`](docs/RELEASE.md), and the associated risks are modelled in [`THREAT_MODEL.md`](THREAT_MODEL.md) under "Release and Deployment Pipeline".

## Continuous Integration

CI (`.github/workflows/ci.yml`) runs with read-only repository permissions and a per-job timeout. The jobs are:

- **build / lint / lockfile** — compile and unit-test the crate, run clippy and rustfmt, and prove `Cargo.lock` is committed and current.
- **reproducible-build** — builds the WASM twice from the same commit, compares the hashes, and publishes the `wasm-sha256` artifact used in release notes.
- **wasm-size** — enforces the WASM size budget recorded in `.wasm-size-baseline`.
- **docker-build** — proves the pinned build image still builds.
- **sdk-version** — blocks `soroban-sdk` bumps that land without an `[sdk-bump]` marker in a commit message.
- **shellcheck** — lints every shell script in the repository.
- **smoke-test** — the *operational* smoke job. It starts a pinned Stellar quickstart container, waits for its RPC endpoint, and dry-runs `deploy.sh` and every supported `interact.sh` action. It validates script wiring, argument parsing and identity plumbing only; it does not build, deploy or invoke the contract.
- **smoke** — the *authoritative end-to-end* smoke job. It builds the WASM from the current commit, deploys it to a fresh local Stellar network, and exercises the real contract through `interact.sh`: initialization, admin listing, VASP registration, threshold set/get, and payment submission with payment-id verification.

The two smoke jobs are intentionally distinct: `smoke` is the source of truth for contract behavior on a local network, while `smoke-test` covers the scripts and their dry-run paths against the quickstart container. A nightly fuzz workflow (`.github/workflows/fuzz.yml`) additionally runs the payment-id uniqueness fuzz campaign.

## Docker Build

`deploy.sh` runs the build inside a Docker image named `complyrail-build:<hash>`, where `<hash>` is the first 12 hex characters of the SHA-256 of the `Dockerfile`, so a modified `Dockerfile` always triggers a rebuild instead of reusing a stale image. `deploy.sh` builds that image automatically if it is not present locally, so you do not normally need to build it yourself. To build an equivalent image manually:

```sh
docker build -t complyrail-build:latest .
```

The build context is trimmed by `.dockerignore`: `.git`, Rust build directories (`target`, `target-repro-*`), the `legacy/` tree, deployment records and secret-shaped local files (`.env*`, `*.pem`, `*.key`) are never sent to the Docker daemon. The image itself copies nothing from the context; it only runs the pinned toolchain against the mounted workspace.

CI also verifies that this image builds successfully.


## VASP Public Key Format

Each VASP is registered with a `BytesN<32>` public key used to receive encrypted IVMS101 payloads. The key must be a valid 32-byte value and **must not be all zeros** — `register_vasp` rejects an all-zero key, since a VASP registered with a zero key cannot receive encrypted IVMS payloads.

## Threshold Jurisdiction Rule

When `submit_payment` decides whether a payment must be held in escrow, it looks up the threshold using the **beneficiary VASP's jurisdiction** (the `to` VASP), not the originating VASP's (#23).

Rationale: the receiving institution is the party that must screen the incoming transfer and collect beneficiary-side IVMS101 information before the transfer settles, so gating on the beneficiary's jurisdiction keeps the escrow decision aligned with the obligation that triggers it. A rule set for jurisdiction `*` applies wherever no jurisdiction-specific rule exists.

## Multi-Admin Approval

When `min_appr` is set to more than 1 (via `set_approval_threshold`), two governance operations require that many distinct admin signatures before they execute:

- **Freeze / unfreeze the registry** (`set_registry_frozen`)
- **Change the approval threshold itself** (`set_approval_threshold`)

Routine per-payment operations — `release_payment`, `reject_payment`, `register_vasp`, `update_vasp_status`, `set_threshold` — still require only a single admin.

### Proposal flow

1. **Any admin** calls `set_registry_frozen` or `set_approval_threshold` as normal. When `min_appr > 1` the function creates a proposal instead of executing immediately, and returns a numeric proposal ID.
2. **Co-signing admins** call `approve_action(caller, proposal_id)`. Each call records one approval. The function returns `false` while the count is below `min_appr`, and `true` when the threshold is reached and the action executes.
3. Once executed the proposal is marked `executed = true`; further calls to `approve_action` on it return `ProposalAlreadyExecuted`.

You can also open a proposal explicitly with `propose_action(caller, ProposalKind)` and retrieve its current state with `get_proposal(proposal_id)`.

### Errors

| Code | Meaning |
|------|---------|
| `ProposalNotFound` (2) | No proposal exists with the given ID |
| `AlreadyApproved` (3) | Caller already voted on this proposal |
| `ProposalAlreadyExecuted` (4) | Proposal has already been executed |
| `ProposalExpired` (5) | Proposal's approval window has passed; it can no longer be approved |

### Proposal lifetime

Each proposal snapshots the required approval count at creation time, so a later change to the live threshold cannot retroactively raise or lower what an already-open proposal needs (#183). A proposal also expires 7 days after creation; `approve_action` rejects any further approval on it after that with `ProposalExpired` (#184). `propose_action`, `set_registry_frozen`, and `set_approval_threshold` all refuse to open a second proposal of the same kind while one is already open and unexpired (#185) — once a proposal is executed or has expired, it no longer blocks a new one of that kind. Executed proposals are not deleted immediately; they become eligible for removal 30 days after execution, and are cleaned up opportunistically (one at a time) whenever a later proposal is created, since Soroban has no scheduled/cron execution to do this on a timer (#184).

### Registry freeze scope

`set_registry_frozen` only gates `submit_payment` (#186). While frozen, `submit_attestation`, `release_payment`, and `reject_payment` still work normally. This is deliberate: the freeze is an emergency switch meant to stop new payments from entering the pipeline while an issue is investigated, not to stop payments already submitted from being resolved. Blocking attestation or admin release/reject during a freeze would strand in-flight payments — including ones unrelated to whatever triggered the freeze — with no way to resolve them until the freeze is lifted, which is a worse operational outcome than the freeze is meant to prevent. See `SECURITY.md` and `THREAT_MODEL.md` attack #10 for the related reasoning on why admin release/reject exists as an always-available resolution path.

## License

Apache License 2.0 — see LICENSE file.

## Security

See [THREAT_MODEL.md](THREAT_MODEL.md) for the actor definitions, trust assumptions, and attack paths covering the status-only recording and attestation flow.

## Legal Notice

ComplyRail is a technical tool, not legal advice. FATF Travel Rule obligations vary by jurisdiction (e.g., EU TFR, FinCEN rules, MAS requirements) and carry real regulatory liability. Any team deploying this to production should have the architecture and IVMS101 handling reviewed by qualified legal/compliance counsel before processing real regulated payments.