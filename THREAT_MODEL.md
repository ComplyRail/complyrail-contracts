# ComplyRail Contracts — Threat Model

This document covers the actors, trust assumptions, and attack paths for the status-only recording and attestation flow. It maps each identified risk to a mitigation in the current code or to an open issue.

---

## Actors

### Admin
- **What it is**: One or more Stellar accounts stored in the `admins` list at initialization time.
- **What it trusts**: Only itself; all state-changing admin calls require `require_auth()`.
- **What it can change**: VASP registrations and status, compliance thresholds, manual release or rejection of any pending payment, addition of new admins, approval threshold.

### Originator VASP
- **What it is**: A registered Stellar account representing the sending Virtual Asset Service Provider.
- **What it trusts**: The contract to record and enforce the payment state correctly.
- **What it can change**: It can submit payments (`submit_payment`) from its own account. It cannot change payment status directly once submitted.

### Beneficiary VASP
- **What it is**: A registered Stellar account representing the receiving VASP.
- **What it trusts**: The contract state for payment details.
- **What it can change**: It can submit the IVMS101 attestation (`submit_attestation`) for a payment directed to it. Only the `to_vasp` address on a payment may attest.

### Beneficiary (end user)
- **What it is**: The end-user address receiving funds.
- **What it trusts**: Both VASPs and the contract to process the payment correctly.
- **What it can change**: Nothing directly on the contract.

---

## Trust Assumptions

1. The admin key(s) are kept secret and are not shared. Compromise of an admin key is an unconditional break of the model.
2. VASP public keys registered on-chain correspond to the keys used to sign off-chain IVMS101 messages. The contract does **not** verify this linkage on-chain; it is enforced off-chain by the VASPs themselves.
3. The off-chain IVMS101 message whose hash is submitted in `submit_attestation` is genuine. The contract stores only the hash; it cannot validate the content.
4. The Stellar ledger timestamp (`env.ledger().timestamp()`) is a reliable-enough proxy for real-world time for VASP registration expiry purposes.

### Release pipeline assumptions

5. Only maintainers with write access can merge to `main`, create or move `v*` tags, or create a GitHub release, and branch/tag protection is actually enforced on the repository settings (see `docs/RELEASE.md`).
6. The GitHub Actions runners, the artifact store and the GitHub release infrastructure faithfully store and serve what CI produced. A compromise of GitHub itself is out of scope.
7. The published WASM SHA-256 in the release notes is treated by deployers as the binding link between source and deployed code. Whoever deploys is responsible for recomputing and comparing it, as described in `docs/RELEASE.md`.


---

## Attack Paths and Mitigations

| # | Attack | Impact | Mitigation | Status |
|---|--------|--------|------------|--------|
| 1 | **Admin key compromise** — attacker gains an admin key and releases or rejects arbitrary payments, adds a rogue VASP, or lowers the threshold to zero. | Critical | Multi-admin setup: require more than one admin approval for sensitive operations (`set_approval_threshold`). Keep keys in HSMs or multisig wallets. | Partial — multi-admin list exists; `set_approval_threshold` is implemented. The `release_payment` and `reject_payment` functions do not yet check the approval count; they accept any single admin. This is an open issue. |
| 2 | **Rogue VASP registration** — an attacker with an admin key registers a fake VASP and submits fraudulent payments. | High | Only admins can register VASPs. VASP entries carry status (`Active`/`Suspended`/`Revoked`) and optional expiry. Revoke or suspend compromised VASPs via `update_vasp_status` (rotation is not supported; `update_vasp_status` changes status only). | Mitigated by admin-only registration. Requires diligence on admin key hygiene (see #1). |
| 3 | **Fake attestation** — a beneficiary VASP submits a hash that does not correspond to a real IVMS101 message. | High | The contract enforces that only the designated `to_vasp` may attest a payment, and rejects an all-zero hash. Authenticity of the message content is an off-chain responsibility; deployers must verify the IVMS101 exchange out-of-band. | Partial — on-chain check is minimal. Full mitigation requires the off-chain IVMS101 protocol. |
| 4 | **Payment ID collision** — a u64 counter overflow (after 2^64 payments) reuses a payment ID. | Low | Payment IDs are the SHA-256 of the submission counter, the ledger timestamp, and the ledger sequence number. SHA-256 output has 2^256 possible values; a collision is not reachable at any realistic payment volume. IDs must be looked up through the on-chain indexes and cannot be derived from the counter. | Acceptable risk. |
| 5 | **Threshold manipulation** — an admin sets a threshold to zero or a very high value, causing all payments to be auto-released or permanently held. | Medium | Only admins can set thresholds. Governance over admin membership limits this risk. | Mitigated by admin-only access. |
| 6 | **Expired VASP submits a payment** — a VASP whose registration has expired attempts to submit a payment. | Low | `submit_payment` checks `expires_at` for both VASPs and panics if expired. | Mitigated. |
| 7 | **Re-entrancy** — a contract call re-enters the ComplyRail contract during execution. | Low | Soroban's execution model does not support re-entrant contract calls within the same transaction. | Mitigated by the platform. |
| 8 | **Denial of service via storage growth** — an attacker submits a large number of payments to fill ledger storage. | Medium | Soroban charges fees per ledger entry. Payments from VASPs require `require_auth()` from the originator VASP, limiting who can spam entries. Any registered VASP can call `submit_payment` without a cap: each call appends to `pay_ids` in instance storage and writes to two persistent index lists. Instance-storage size affects every call, so unchecked growth in `pay_ids` raises the per-call cost of unrelated admin operations. Related to index sharding (#28). | Partially mitigated by fee model and auth requirements. No per-VASP or global submission cap is currently enforced; adding one is an open issue (see below). |
| 9 | **Admin added without quorum** — a single admin calls `add_admin` to add a rogue admin without consensus. | High | `add_admin` currently requires only one admin signature. A multi-sig approval flow for `add_admin` is not yet implemented. | **Open issue** — pending multi-admin approval quorum enforcement. |
| 10 | **Off-chain IVMS101 message never delivered** — the originator VASP submits a payment but never sends the off-chain message, leaving funds held indefinitely. | Medium | Admin can manually release or reject via `release_payment` / `reject_payment`. Deployers should define a maximum hold time policy enforced by the admin. | Partial — no on-chain timeout; policy is off-chain. |
| 11 | **Malicious CI change ships unsigned code** — a pull request modifies `.github/workflows/` or the build toolchain so that the published WASM is not built from the reviewed source, or so that CI exfiltrates secrets. | High | CI changes are reviewable diff like any other change; all workflow steps run under `permissions: contents: read` and only widen scopes per job with justification. All third-party actions are pinned to full commit SHAs. Every job sets an explicit `timeout-minutes`, so a wedged job fails instead of holding a runner. | Mitigated by review and least privilege; the review requirement on workflow diffs is a hard assumption and must not be relaxed. |
| 12 | **Artifact or hash substitution between build and release** — an attacker with write access replaces the `wasm-sha256` artifact or edits the hash in the release notes so it matches a different WASM. | High | The release hash is produced only by the `reproducible-build` job, which also rebuilds twice and compares hashes before publishing. The release procedure in `docs/RELEASE.md` requires a second maintainer who did not author the release PR to rebuild the tagged commit locally and confirm the hash before the release is published, recording the verification in the release notes. | Partial — depends on maintainers actually performing the independent rebuild; there is no automated second-signer check yet. |
| 13 | **Tag or release mutated after publication** — a released `vX.Y.Z` tag is force-moved or deleted, so the published hash no longer corresponds to what the tag points at. | Medium | Tag protection rules restrict `v*` tags to commits on `main`, and forbid deleting or force-updating released tags. Release notes retain the hash; deployers verifying against the notes detect any drift. | Partial — relies on repository tag-protection settings remaining enabled. |
| 14 | **Deployer machines or deploy keys compromise the source→chain link** — an attacker builds from a dirty or untagged tree (or swaps the local WASM) and deploys code that was never released. | High | `deploy.sh` refuses to run with uncommitted changes, records both the local and the fetched on-chain WASM hash plus the exact commit in `deployments/<network>.json`, and refuses to overwrite an existing deployment record without `--force`. `DEPLOYMENT.md` and `docs/RELEASE.md` require deploying from a signed tag and comparing the on-chain hash with the release-note hash. | Partial — the checks are script-level; a compromised deployer host can bypass them. |


---

## Proposal flow and single-admin operations

Sensitive governance operations — freezing or unfreezing the registry and
changing the approval threshold — go through a `Proposal`/`ProposalKind` flow
in `src/types.rs`. A proposing admin creates a `Proposal` record carrying a
`ProposalKind` variant (`FreezeRegistry`, `UnfreezeRegistry`, or
`SetApprovalThreshold`). Other admins then call `approve_action` to record
their approval. When the approval count reaches `min_appr` (the value stored
under the `min_appr` key, readable via `get_approval_threshold`) the proposal
executes automatically.

Routine per-payment operations — `release_payment`, `reject_payment`,
`register_vasp`, `set_threshold`, and `add_admin` — remain single-admin: any
one admin can call them without raising a proposal. This matches the design
described in the README under "Admin Controls" and "Current Limitations".

There is no `PendingApproval` type in the contract. `src/types.rs` defines
`Proposal` (the in-flight record) and `ProposalKind` (the discriminated union
of governable actions).

---

## Open Issues

- **Multi-admin quorum for single-admin operations** (attacks #1, #9): `release_payment`, `reject_payment`, and `add_admin` accept any single admin. The existing `Proposal`/`ProposalKind` flow covers governance operations (freeze/unfreeze, threshold change) but does not yet extend to per-payment operations. Extending quorum enforcement to those functions is an open issue.
- **On-chain hold timeout**: No automatic release or escalation after a configurable period. This is an operational gap for the scenario in attack #10.
- **Payment submission cap** (attack #8): Any registered VASP can call `submit_payment` without a per-VASP or global limit. Each submission appends to `pay_ids` in instance storage and writes to two persistent index lists; growth in `pay_ids` raises the ledger-entry cost of every subsequent call, including unrelated admin operations. A decision on the right cap (per-VASP, global, or both) has not been made yet. Options: (a) a per-VASP limit enforced at submission time — straightforward but may be too restrictive for high-volume VASPs; (b) a global limit across all VASPs — simpler to reason about but harder to tune; (c) no hard cap, relying on `prune_resolved_payments` to keep storage bounded in practice. The current stance is to rely on the existing fee model and `prune_resolved_payments` until volume data from testnet informs a concrete cap value.
- **Release pipeline enforcement is procedural, not automated** (attacks #12–#14): the second-maintainer hash verification and the tag-protection rules described in `docs/RELEASE.md` are not checked by any automated gate. An automated release workflow that builds the tagged commit, attaches the hash, and requires a reviewer approval before publishing would close this gap.

---

## Release and Deployment Pipeline

The pipeline that turns reviewed source into deployed on-chain code is part of
the trust boundary. Its stages and their owners:

1. **CI on pull request and `main`** — builds, lints, verifies the lockfile,
   proves the build reproducible, checks the WASM size budget, builds the
   Docker image, lints the shell scripts, and runs both smoke jobs (see the
   coverage description in `README.md → Continuous Integration`). Owner:
   GitHub Actions runners; risk: attack #11.
2. **Tag and release** — a maintainer tags a green merge commit and publishes a
   GitHub release carrying the CI-produced WASM SHA-256. Owners: maintainers
   with write access; approvals and verification steps are defined in
   `docs/RELEASE.md`; risks: attacks #12 and #13.
3. **Deployment** — a maintainer runs `deploy.sh` from the tagged commit with a
   clean tree; the script records local and on-chain hashes in
   `deployments/<network>.json`. Owner: the deploying maintainer's machine and
   Stellar key; risk: attack #14.

The build container used by CI and `deploy.sh` is defined by the `Dockerfile`
and receives only a minimal context: `.dockerignore` excludes `.git`, Rust
build directories, the `legacy/` tree, deployment records and secret-shaped
local files from ever reaching the Docker daemon (#257).


---

## Scripts and CI

The `deploy.sh` and `interact.sh` scripts, and the CI workflows under
`.github/workflows/`, are part of the operational attack surface. This section
models the risks specific to those components.

### Actors

| Actor | Description |
|-------|-------------|
| **Deployer** | Holds the Stellar identity (`stellar keys`) used to sign the deployment transaction. Can set the initial admin address on-chain. |
| **CI runner** | The GitHub Actions runner executing `.github/workflows/ci.yml`. It has read access to the repository and runs builds and tests. It does not hold deployment keys. |
| **Repository maintainer** | A developer with write access to the repository. Can merge pull requests that modify scripts or CI workflows. |
| **Workflow editor** | Anyone who can open a PR modifying `.github/workflows/`. Their changes run in an isolated PR context (read-only token) but can be merged by a maintainer. |

### Trust assumptions

1. The deployer's Stellar identity (private key) is kept secret and is not checked into the repository or exposed through CI logs.
2. CI runners are ephemeral; they do not persist keys or state between jobs.
3. The `.github/CODEOWNERS` file and branch protection rules enforce code-owner review on changes to `deploy.sh`, `interact.sh`, and `.github/workflows/`.
4. The Docker build image is content-addressed by Dockerfile SHA256 (`deploy.sh` tags images by `sha256sum Dockerfile`) so a changed Dockerfile always triggers a rebuild.

### Attack paths and mitigations

| # | Attack | Impact | Mitigation | Status |
|---|--------|--------|------------|--------|
| 38 | **Secret key leakage via CI logs** — a workflow step accidentally prints a deployer key or mnemonic. | Critical | CI jobs do not hold deployment keys; they build and test only. The `deploy.sh` script is run manually by the deployer, not in CI. No `STELLAR_SECRET_KEY` environment variable is referenced in any workflow. | Mitigated by design. Maintainers must audit new workflow steps for accidental key printing. |
| 52 | **Malicious workflow injection** — a PR modifies a CI workflow to exfiltrate secrets or deploy to mainnet. | High | GitHub Actions `pull_request` events use a read-only `GITHUB_TOKEN`; they cannot access repository secrets. `push` events (which can access secrets) run only on `main` after a code-owner-reviewed merge. `.github/CODEOWNERS` requires owner review for all workflow changes. | Mitigated by token scope. Requires branch protection to enforce code-owner review; administrators must verify this setting after any branch-protection change. |
| 57 | **Deployment to wrong network** — `deploy.sh` or `interact.sh` targets mainnet when testnet was intended. | High | `deploy.sh` requires an explicit `--mainnet` flag for the `public` network and prompts for the network name before proceeding. `interact.sh` likewise requires `--mainnet` and prompts unless `--yes` is passed. The deploy script refuses to run from a dirty working tree so the deployed WASM matches the recorded commit. | Mitigated. Social-engineering risk remains: a maintainer could be tricked into adding `--mainnet` to a CI step. Treat CI workflow changes with the same scrutiny as source changes. |
| — | **Stale or tampered build image** — a cached Docker image is reused with a different Dockerfile, producing an artifact that differs from what `cargo build` would produce from source. | Medium | `deploy.sh` tags build images by `sha256sum Dockerfile`. A changed Dockerfile produces a new tag and forces a rebuild. CI pins action versions by commit SHA. | Mitigated. |
| — | **Supply-chain attack via unpinned actions** — a CI action is updated at its tag to include malicious code. | Medium | All GitHub Actions in `ci.yml` are pinned to their commit SHA. Dependabot is configured to open PRs for action updates, which go through code-owner review. | Mitigated. |
| — | **WASM hash mismatch** — the on-chain WASM differs from the locally built artifact, indicating the wrong binary was deployed. | High | `deploy.sh` fetches the on-chain WASM after deployment and compares its SHA-256 against the local artifact. A mismatch aborts with a non-zero exit code. The reproducible-build CI job also compares two independent builds to confirm determinism. | Mitigated. |

### Scope note

The scripts sign Stellar transactions using local key material managed by the
Stellar CLI (`stellar keys`). They do not custody funds, but they can call
`initialize`, `register_vasp`, `release_payment`, and other admin-only contract
functions. Any host running `deploy.sh` or `interact.sh` with a live admin key
is a privileged execution environment and should be treated accordingly: use
dedicated hardware or HSM-backed keys for mainnet operations.

---

## Scope

This threat model covers the on-chain contract and the deployment scripts
(`deploy.sh`, `interact.sh`) and CI workflows (`.github/workflows/`). It does
not cover the off-chain IVMS101 exchange, the dashboard, the indexer, or key
management infrastructure beyond the notes above. Those surfaces have their own
risk profiles and should be modelled separately.
