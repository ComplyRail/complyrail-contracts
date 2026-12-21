# Security Policy

## Supported Versions

| Version | Supported |
| ------- | --------- |
| Phase 2 (v0.2.x) | ✅ |
| Phase 1 (v0.1.x) | ❌ |

## Reporting a Vulnerability

**Do not open a public GitHub issue for a security vulnerability.**

Please report vulnerabilities privately by emailing **security@complyrail.dev**.

Include:
- A description of the vulnerability and its potential impact.
- Steps to reproduce or a proof-of-concept.
- The contract version or commit hash affected.

You will receive an acknowledgement within **48 hours** and a status update within **7 days**.

If the vulnerability is confirmed we will coordinate a fix and disclose it publicly once a patched version is deployed. We credit researchers by name in the release notes unless you request anonymity.

## Scope

In scope:
- `src/lib.rs` and `src/types.rs` contract logic
- Authorization and access-control bypass
- Storage key collisions that could corrupt VASP or payment records
- Incorrect threshold evaluation that bypasses compliance gating
- Tampering with the CI/release pipeline that could cause published or
  deployed WASM to diverge from the reviewed source (see
  [`docs/RELEASE.md`](docs/RELEASE.md) and the "Release and Deployment
  Pipeline" section of [`THREAT_MODEL.md`](THREAT_MODEL.md))

Out of scope:
- Off-chain IVMS101 message handling (outside this repository)
- Stellar network-layer issues (report to the Stellar Development Foundation)
- Issues in third-party dependencies (report upstream)

## Registry Freeze Scope (#186)

`set_registry_frozen` is an emergency switch that only blocks `submit_payment`. It does not block `submit_attestation`, `release_payment`, or `reject_payment`. This is intentional: the freeze exists to stop new payments from being created while an incident is investigated, not to stop resolution of payments that already exist. Extending the freeze to those three functions would strand every in-flight payment — including ones with no connection to whatever triggered the freeze — until an admin lifts it, which is a worse outcome for VASPs than leaving their normal resolution paths open. Admin release/reject already functions as the always-available recourse described in `THREAT_MODEL.md`'s attack #10, and that recourse should not itself be disabled by the same switch meant to contain a different problem.
