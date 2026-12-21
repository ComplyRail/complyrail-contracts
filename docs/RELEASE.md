# Release Process

This document defines how a version of the ComplyRail contracts is published:
who may publish it, which approvals are required, and how the published WASM
hash links the release to the exact source commit. It exists because the WASM
SHA-256 published in the release notes is the only artifact that ties deployed
on-chain code back to a source tree (#258).

## Who can publish

| Capability | Who | Guard |
| --- | --- | --- |
| Merge a pull request to `main` | Maintainers with write access, subject to the required reviews configured in branch protection for `main` | Branch protection: required approving reviews, dismissal of stale approvals, and no direct pushes |
| Create or move a tag `vX.Y.Z` | Maintainers with write access | Tag protection rules restrict `v*` tags to `main`-pointing commits and forbid deletion or force-updating a released tag |
| Create a GitHub release | Maintainers with write access | Release must reference a protected tag |
| Trigger `workflow_dispatch` on CI or the fuzz workflow | Maintainers with write access | Workflows run with `permissions: contents: read` |

Anyone may open a pull request. Only the maintainers listed in
`README.md → Code Owners` may merge one, and nobody may bypass CI by pushing
directly to `main`.

## Required approvals

1. **Code review approval(s)** on the release PR, per the branch protection rule
   for `main`. CI (build, lint, reproducible build, wasm size, docker build,
   shellcheck, both smoke jobs) must be green on the exact merge commit.
2. **Release approval**: a second maintainer, who did not author the release PR,
   approves the tag and the published hash before the release is published.
   The approving maintainer records their approval in the release notes
   ("Approved-by: <maintainer>, SHA-256 verified: yes/no").
3. **Mainnet deployment approval**: deployments to the public network require
   the audit sign-off and confirmations described in
   `DEPLOYMENT.md → Mainnet Deployment`. Testnet deployments need a single
   maintainer.

## Release steps

1. Confirm the merge commit on `main` has green CI, including the
   `reproducible-build` job, which publishes the `wasm-sha256` artifact.
2. Tag the exact merge commit: `git tag -s vX.Y.Z <merge-sha>` and push the tag.
   Signed tags are preferred; the signing key belongs to the releasing
   maintainer.
3. Create the GitHub release from the tag. Attach the `wasm-sha256` artifact
   (the file contains `<sha256>  complyrail_contracts.wasm`) and paste the hash
   into the release notes body.
4. A second maintainer verifies the hash independently:
   ```sh
   git checkout vX.Y.Z
   cargo build --locked --release --target wasm32v1-none
   sha256sum target/wasm32v1-none/release/complyrail_contracts.wasm
   ```
   The local hash must equal the published hash byte for byte. The verifier
   records the result in the release notes before the release is published.
5. Deploy from the tagged commit only, with a clean working tree
   (`deploy.sh` refuses a dirty tree). `deploy.sh` records both the local and
   the on-chain WASM hash in `deployments/<network>.json`; the on-chain hash
   must match the release-note hash for the same commit.

## Hash chain and how to check it

The integrity story is a chain of hashes, and every link is checkable by an
outside party:

- **Source → WASM**: build the tagged commit locally with
  `cargo build --locked --release --target wasm32v1-none`. The committed
  `Cargo.lock` and `rust-toolchain.toml` pin the dependency graph and compiler.
  CI additionally builds twice per run and fails if the two builds differ.
- **WASM → release notes**: the SHA-256 published in the release notes is
  produced by CI from the tagged commit, not typed in by hand.
- **Release notes → on-chain code**: after deployment, fetch the on-chain WASM
  (`stellar contract fetch --id <contract-id> --network <net> --out f.wasm`),
  hash it, and compare with the release-note hash and with the
  `onChainWasmHash` field in `deployments/<network>.json`.

A mismatch anywhere in this chain means the deployed code is not the reviewed
source, and the deployment must not be trusted until reconciled.

## What this process deliberately does not provide

- There is no signature over the WASM artifact itself today; the tag signature
  and the published hash are the integrity anchors.
- GitHub Actions runners and the artifact store are trusted infrastructure;
  their compromise is out of scope for this document and is covered by the
  release-pipeline section of `THREAT_MODEL.md`.
