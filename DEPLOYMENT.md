# ComplyRail Contracts - Stellar Deployment Guide

Deploy the ComplyRail smart contracts to Stellar testnet or mainnet.

## Prerequisites

### Install Tools

**Using Docker (Recommended):**
```bash
# Build the pinned build image (any local tag works; deploy.sh builds and
# tags its own complyrail-build:<dockerfile-hash> image on demand)
docker build -t complyrail-build:latest .

# Build contract in Docker
docker run --rm -v "$(pwd)":/workspace complyrail-build:latest
```

The image is defined by the `Dockerfile` and has no dependency on repository
state: it installs the pinned Rust toolchain and Stellar CLI and runs the build
against the mounted workspace. `deploy.sh` tags its own image with the
SHA-256-derived hash of the `Dockerfile` (`complyrail-build:<hash>`) so a
changed `Dockerfile` always triggers a rebuild; building `complyrail-build:latest`
manually is only needed if you want to run the container yourself. CI builds
this image on every push to catch breakage.

The `.dockerignore` file at the repository root keeps the build context
minimal: `.git`, `target/`, the CI reproducibility scratch directories, the
`legacy/` tree, deployment records and secret-shaped local files (`.env*`,
`*.pem`, `*.key`) are excluded, so they are never sent to or cached by the
Docker daemon.

**Or locally:**
```bash
# Install Rust and Stellar CLI
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs -o /tmp/rustup-init.sh
sh /tmp/rustup-init.sh
source $HOME/.cargo/env
rustup toolchain install 1.85.0
rustup default 1.85.0
rustup target add wasm32v1-none

# Install Stellar CLI
cargo install --locked stellar-cli --version 22.8.1
```

### Set Up Wallet

```bash
# Generate new keypair (save the secret key securely!)
stellar keys generate --network testnet alice
```

Or use existing secret key:
```bash
stellar keys add alice --secret-key SXXX...
```

The deployment scripts check that the `stellar` binary is installed and abort
if it is not found. They do not check the version. If you need a specific
version, install it with
`cargo install --locked stellar-cli --version 22.8.1 --force`.

## Deployment Steps

### 1. Build the Contract

```bash
# Build the build image first (optional; deploy.sh builds and tags its own
# complyrail-build:<dockerfile-hash> image on demand)
docker build -t complyrail-build:latest .

# Docker build
docker run --rm -v "$(pwd)":/workspace complyrail-build:latest

# Or with Rust installed locally
cargo build --release --target wasm32v1-none
```

Output: `target/wasm32v1-none/release/complyrail_contracts.wasm`

### 1a. Reproducible Build Verification

Builds of the same commit must produce byte-identical WASM. CI builds the contract
twice and compares the SHA-256 of both artifacts.

To verify locally:

```bash
# Build twice from a clean tree
cargo clean && cargo build --release --target wasm32v1-none
sha256sum target/wasm32v1-none/release/complyrail_contracts.wasm > /tmp/hash1

cargo clean && cargo build --release --target wasm32v1-none
sha256sum target/wasm32v1-none/release/complyrail_contracts.wasm > /tmp/hash2

# The two hashes must match
diff /tmp/hash1 /tmp/hash2 && echo "Reproducible build OK"
```

To check the deployed WASM against the published release hash:

```bash
# Fetch the on-chain WASM for the deployed contract and hash it
stellar contract fetch --id $CONTRACT_ID --network testnet \
  --out /tmp/deployed.wasm
sha256sum /tmp/deployed.wasm

# Compare with the hash published in the release notes for the same commit
```

### 1b. Release Publishing

The verified hash is published by `.github/workflows/release.yml`, not by hand.
Pushing a version tag (`vX.Y.Z`, optionally with a pre-release suffix) triggers a
workflow that builds the WASM twice from that commit, fails if the two SHA-256
hashes differ, and then creates a GitHub release for the tag with the WASM and a
`wasm-sha256.txt` checksum file attached. The release notes carry the hash, the
build commit and the artifact size, so the comparison step above always has a
published value to compare against.

```bash
git tag -a v1.2.3 -m "ComplyRail Contracts 1.2.3"
git push origin v1.2.3
```

The workflow refuses non-semver tags and refuses to overwrite an existing
release, so a published hash is never replaced silently.

### 2. Deploy to Testnet

```bash
# Set network
export SOROBAN_RPC_URL=https://soroban-testnet.stellar.org
export SOROBAN_NETWORK_PASSPHRASE="Test SDF Network ; September 2015"

# Deploy (keep the contract ID!)
CONTRACT_ID=$(stellar contract deploy \
  --wasm target/wasm32v1-none/release/complyrail_contracts.wasm \
  --source alice \
  --network testnet)

echo "Contract ID: $CONTRACT_ID"
```

### 3. Initialize Contract

```bash
# Set the contract admin
stellar contract invoke \
  --id $CONTRACT_ID \
  --source alice \
  --network testnet \
  -- initialize \
  --admin "GXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX"
```

### Network Argument Handling

The scripts accept only `testnet` or `public` as the network argument and
reject anything else. Deploying to `public` (mainnet) additionally requires
the `--mainnet` flag as an explicit safety confirmation:

```bash
./deploy.sh testnet
./deploy.sh public --mainnet
```

### 4. Record the Deployed Version

After initialization, store the contract version alongside the contract ID in your deployment record:

```bash
# Query the on-chain version
CONTRACT_VERSION=$(stellar contract invoke \
  --id $CONTRACT_ID \
  --source alice \
  --network testnet \
  -- version)

echo "Contract ID: $CONTRACT_ID"
echo "Contract version: $CONTRACT_VERSION"
```

Include both values in your deployment log or secrets manager so you can tell which build is running on each network.

## Interacting with Contract

`interact.sh` signs every invocation with the identity named in the
`SIGNER` environment variable. There is no default: the script exits
with an error if `SIGNER` is unset, and also fails if the named
identity does not exist in the local Stellar CLI keystore.

```bash
# Required: the identity used to sign every invocation
export SIGNER=alice
```

### Register a VASP

`register_vasp` requires six arguments: `caller` (the admin signing the call),
`vasp` (the VASP's Stellar address), `name`, `jurisdiction` (ISO 3166-1 alpha-2),
`public_key` (the VASP's 32-byte ed25519 key as a hex string), and `expiry_days`
(pass `null` for no expiry).

```bash
stellar contract invoke \
  --id $CONTRACT_ID \
  --source $SIGNER \
  --network testnet \
  -- register_vasp \
  --caller "GXXXXXXX..." \
  --vasp "GCYYYYYYY..." \
  --name "Example VASP" \
  --jurisdiction "US" \
  --public_key "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" \
  --expiry_days null
```

### Submit a Payment

`submit_payment` requires five arguments: `from_vasp`, `to_vasp`, `beneficiary`
(the end-user address receiving funds), `asset` (the asset contract address), and
`amount` (in the asset's smallest unit). There is no `data_hash` parameter.

```bash
stellar contract invoke \
  --id $CONTRACT_ID \
  --source $SIGNER \
  --network testnet \
  -- submit_payment \
  --from_vasp "GXXXXXXX..." \
  --to_vasp "GCYYYYYYY..." \
  --beneficiary "GBZZZZZZZ..." \
  --asset "GDAAAAAAAAA..." \
  --amount "1000"
```

### Check Payment Status

Payment IDs are 32-byte values returned by `submit_payment` as a hex string.
Pass the hex string exactly as returned — do not use a human-readable label.

```bash
stellar contract invoke \
  --id $CONTRACT_ID \
  --source $SIGNER \
  --network testnet \
  -- get_payment_status \
  --payment_id "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2"
```

## Contract Functions

### Admin Functions
- `initialize(admin: Address)` — Set the contract admin
- `set_threshold(caller, asset, jurisdiction, amount)` — Set compliance threshold
- `release_payment(caller, payment_id, reason)` — Release a pending or held payment
- `reject_payment(caller, payment_id, reason)` — Reject a payment

### User Functions
- `register_vasp(caller, vasp, name, jurisdiction, public_key, expiry_days)` - Register VASP
- `submit_payment(from_vasp, to_vasp, beneficiary, asset, amount)` - Submit payment
- `submit_attestation(payment_id, ivms_hash)` - Submit IVMS101 attestation

### Query Functions
- `get_vasp(vasp: Address)` — Get the full VASP registry entry
- `get_payment_status(payment_id)` — Get payment status and resolution timestamp
- `get_threshold(asset, jurisdiction)` — Get threshold for an asset/jurisdiction pair

## Security Checklist

- [ ] Generate new keypair for testnet testing
- [ ] Fund testnet account: https://friendbot.stellar.org
- [ ] Test all contract functions on testnet first
- [ ] Verify contract bytecode before mainnet deployment:
  ```bash
  # Compute the SHA-256 hash of the local WASM binary
  sha256sum target/wasm32v1-none/release/complyrail_contracts.wasm

  # Fetch the on-chain WASM hash for the deployed contract
  stellar contract info --id $CONTRACT_ID --network testnet | grep wasm_hash

  # The two hashes must match before proceeding to mainnet.
  # For reproducible builds, see the Docker build instructions above (Prerequisites).
  ```
- [ ] Confirm the deployed WASM SHA-256 matches the hash published in the release notes
- [ ] Confirm the deployment follows the approvals and hash-verification chain in [`docs/RELEASE.md`](docs/RELEASE.md), including an independent rebuild of the tagged commit by a maintainer who did not author the release PR
- [ ] Multi-sig setup for critical operations (recommended)
- [ ] Audit contract code before mainnet
- [ ] Use testnet for 7+ days to verify stability

## Mainnet Deployment

Same process as testnet, but:

```bash
export SOROBAN_RPC_URL=https://soroban.stellar.org
export SOROBAN_NETWORK_PASSPHRASE="Public Global Stellar Network ; September 2015"

# Deploy with formal audit approval
stellar contract deploy \
  --wasm target/wasm32v1-none/release/complyrail_contracts.wasm \
  --source mainnet_admin \
  --network public
```

Mainnet deployments must pass `--mainnet` to the scripts as an explicit
confirmation; without it the scripts refuse to target `public`.

## Rollback and Upgrade

The ComplyRail contract is **not upgradeable**. There is no on-chain upgrade function; once deployed, the bytecode is fixed.

### If a bug is found after deployment

Because the contract cannot be patched in place, the recovery path is a full migration to a new contract:

1. **Deploy a fixed contract** following the deployment steps above.
2. **Freeze the old contract** to stop new payments from entering it. Any admin
   calls `set_registry_frozen` to do this — when `min_appr` is 1 the freeze
   takes effect immediately; when `min_appr > 1` a proposal is opened and must
   collect the required number of admin approvals before it executes. While
   frozen, `submit_payment` is rejected; in-flight payments can still be
   attested, released, or rejected normally.
3. **Identify in-flight payments** that are still `Pending` in the old contract:
   ```bash
   # Inspect individual payment IDs to find any that remain pending
   stellar contract invoke \
     --id $OLD_CONTRACT_ID \
     --source alice \
     --network public \
     -- get_payment_status \
     --payment_id "<id>"
   ```
4. **Re-submit those payments** against the new contract so they can be completed there.
5. **Re-register all VASPs** in the new contract:
   ```bash
   stellar contract invoke \
     --id $NEW_CONTRACT_ID \
     --source alice \
     --network public \
     -- register_vasp \
     --caller "<admin_address>" \
     --vasp "<vasp_address>" \
     --name "<name>" \
     --jurisdiction "<code>" \
     --public_key "<32-byte hex>" \
     --expiry_days "<days>"
   ```
6. **Update all integrations** (SDKs, apps, off-chain services) to point to the new contract ID.
7. **Communicate the migration** to all VASP operators and downstream consumers before switching over.

The old contract remains on-chain and read-only; it cannot be deleted or paused automatically.

### Deployment checklist addition

- [ ] Record the deployed contract ID and the commit SHA it was built from
- [ ] Keep the old contract ID available for read-only audit queries during migration

## Troubleshooting

**"insufficient fee"**
- Account needs more XLM for fees

**"Contract compile error"**
- Check stellar-sdk version matches contract code
- Rebuild with `cargo clean && cargo build`

**"Unauthorized"**
- Check admin permissions
- Verify signer account

**"Invalid jurisdiction code"**
- Use 2-letter ISO country codes (US, GB, SG, etc.)

## Environment Variables

```bash
# For automation
export SOROBAN_RPC_URL="https://soroban-testnet.stellar.org"
export SOROBAN_NETWORK_PASSPHRASE="Test SDF Network ; September 2015"
export CONTRACT_ID="CXXXXXXX..."

# Required by interact.sh: identity used to sign invocations (no default)
export SIGNER="alice"
```

## Resources

- Stellar Docs: https://developers.stellar.org/learn/build/smart-contracts
- Stellar CLI: https://github.com/stellar/stellar-cli
- Testnet Explorer: https://testnet.stellar.expert/
- Mainnet Explorer: https://stellar.expert/
