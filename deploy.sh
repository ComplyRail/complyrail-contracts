#!/bin/bash
set -e

# Run from the script's own directory so relative paths (Dockerfile, target/,
# deployments/, git metadata) resolve correctly from any working directory (#278).
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
cd "$SCRIPT_DIR"

# ComplyRail Contracts Deployment Script
# Usage: ./deploy.sh [testnet|public] [account_name] [--mainnet] [--dry-run] [--yes]

DRY_RUN=false
ASSUME_YES=false
MAINNET_FLAG=false
FORCE=false
POSITIONAL=()

usage() {
  echo "Usage: ./deploy.sh [testnet|public] [account_name] [--mainnet] [--dry-run] [--yes] [--force]"
}

# Unknown flags are rejected (#252): a misspelled flag used to fall through to
# the positional list and silently change nothing, so the deploy still ran.
for arg in "$@"; do
  case "$arg" in
    --dry-run)
      DRY_RUN=true
      ;;
    --yes|-y)
      ASSUME_YES=true
      ;;
    --mainnet)
      MAINNET_FLAG=true
      ;;
    --force)
      FORCE=true
      ;;
    -*)
      echo "❌ Error: unknown flag '$arg'"
      usage
      exit 1
      ;;
    *)
      POSITIONAL+=("$arg")
      ;;
  esac
done

# Only the network and the account name are positional (#252); anything more
# is a mistake and must fail instead of being silently ignored.
if [ "${#POSITIONAL[@]}" -gt 2 ]; then
  echo "❌ Error: too many positional arguments (expected at most a network and an account name)."
  usage
  exit 1
fi

NETWORK="${POSITIONAL[0]:-testnet}"
ACCOUNT="${POSITIONAL[1]:-alice}"

# Fail closed: only testnet or public are accepted
if [ "$NETWORK" != "testnet" ] && [ "$NETWORK" != "public" ]; then
  echo "❌ Error: Unknown network '$NETWORK'."
  usage
  exit 1
fi

# Require an explicit --mainnet flag for the public network
if [ "$NETWORK" = "public" ] && [ "$MAINNET_FLAG" != true ]; then
  echo "❌ Error: Deploying to the public network requires the explicit --mainnet flag."
  echo "Usage: ./deploy.sh public [account_name] --mainnet"
  exit 1
fi

# Check the Stellar CLI is available (a dry run does not call it)
if [ "$DRY_RUN" = false ]; then
  if ! command -v stellar &> /dev/null; then
    echo "❌ Error: stellar CLI not found. Please install the Stellar CLI."
    exit 1
  fi
  echo "🔧 Stellar CLI: $(stellar --version)"
  echo ""
fi

# Refuse to deploy from a dirty working tree (#214).
# A dirty tree means the recorded commit does not match what was actually built.
if [ "$DRY_RUN" = false ]; then
  if ! git diff --quiet || ! git diff --cached --quiet; then
    echo "❌ Error: working tree has uncommitted changes."
    echo "   The recorded commit would not match the built WASM."
    echo "   Commit or stash your changes before deploying."
    exit 1
  fi
fi

# Echo a command instead of running it when in dry-run mode.
run() {
  if [ "$DRY_RUN" = true ]; then
    echo "[dry-run] $*"
  else
    "$@"
  fi
}

echo "🚀 Deploying ComplyRail Contracts to $NETWORK..."
echo "Account: $ACCOUNT"
if [ "$DRY_RUN" = true ]; then
  echo "Mode: dry-run (no commands will be executed)"
fi
echo ""

# Set network variables
if [ "$NETWORK" = "testnet" ]; then
  export SOROBAN_RPC_URL="https://soroban-testnet.stellar.org"
  export SOROBAN_NETWORK_PASSPHRASE="Test SDF Network ; September 2015"
  echo "🔗 Network: https://soroban-testnet.stellar.org"
  echo "📊 Explorer: https://testnet.stellar.expert/"
else
  export SOROBAN_RPC_URL="https://soroban.stellar.org"
  export SOROBAN_NETWORK_PASSPHRASE="Public Global Stellar Network ; September 2015"
  echo "🔗 Network: https://soroban.stellar.org"
  echo "📊 Explorer: https://stellar.expert/"
fi

echo ""

# Mainnet safety: show what will be affected and require explicit confirmation.
if [ "$NETWORK" = "public" ]; then
  echo "⚠️  You are about to perform an action on the PUBLIC (mainnet) network."
  if [ "$DRY_RUN" = false ]; then
    ADMIN_PREVIEW=$(stellar keys address "$ACCOUNT" --network "$NETWORK" 2>/dev/null || echo "<unknown>")
  else
    ADMIN_PREVIEW="<unknown>"
  fi
  echo "Admin: $ADMIN_PREVIEW"
  if [ "$ASSUME_YES" = true ]; then
    echo "Proceeding without confirmation (--yes)."
  else
    read -r -p "Type the network name (public) to confirm: " CONFIRM
    if [ "$CONFIRM" != "public" ]; then
      echo "❌ Confirmation failed. Aborting."
      exit 1
    fi
  fi
  echo ""
fi
# Tag the build image with the SHA256 of the Dockerfile so a changed
# Dockerfile always triggers a rebuild instead of reusing a stale image.
DOCKERFILE_HASH=$(sha256sum Dockerfile | cut -c1-12)
IMAGE="complyrail-build:${DOCKERFILE_HASH}"

# Build contract
echo "📦 Building contract..."
if command -v docker &> /dev/null; then
  if ! docker image inspect "$IMAGE" &> /dev/null; then
    echo "🐳 Build image $IMAGE not found locally, building it..."
    run docker build -t "$IMAGE" .
  fi
  run docker run --rm --user "$(id -u):$(id -g)" -v "$(pwd)":/workspace "$IMAGE"
elif command -v cargo &> /dev/null; then
  run cargo build --release --target wasm32v1-none
else
  echo "❌ Error: Neither Docker nor Cargo found. Please install one."
  exit 1
fi

WASM_FILE="target/wasm32v1-none/release/complyrail_contracts.wasm"

if [ "$DRY_RUN" = false ] && [ ! -f "$WASM_FILE" ]; then
  echo "❌ Error: WASM file not found at $WASM_FILE"
  exit 1
fi

echo "✅ Contract built successfully"
echo "📄 WASM: $WASM_FILE"
if [ "$DRY_RUN" = false ]; then
  echo "📊 Size: $(du -h "$WASM_FILE" | cut -f1)"
fi
echo ""

# Deploy contract
echo "🚀 Deploying contract..."
if [ "$DRY_RUN" = true ]; then
  echo "[dry-run] stellar contract deploy --wasm $WASM_FILE --source $ACCOUNT --network $NETWORK"
  CONTRACT_ID="<dry-run>"
else
  DEPLOY_OUTPUT=$(stellar contract deploy \
    --wasm "$WASM_FILE" \
    --source "$ACCOUNT" \
    --network "$NETWORK" \
    2>&1) || true

  # Extract the contract ID (strkey: C followed by 55 base32 chars)
  CONTRACT_ID=$(echo "$DEPLOY_OUTPUT" | grep -oE 'C[A-Z2-7]{55}' | head -n1 || echo "")

  if [ -z "$CONTRACT_ID" ]; then
    echo "❌ Error: Could not find a contract ID in the deployment output."
    echo "⚠️  Deployment output:"
    echo "$DEPLOY_OUTPUT"
    exit 1
  fi
fi

echo "✅ Contract deployed!"
echo ""
echo "📋 Contract ID: $CONTRACT_ID"
echo ""
echo "💾 Save this for future interactions:"
echo "export CONTRACT_ID=$CONTRACT_ID"
echo ""

# Initialize contract with admin
echo "🔑 Initializing contract with admin..."
if [ "$DRY_RUN" = true ]; then
  echo "[dry-run] stellar keys address $ACCOUNT --network $NETWORK"
  ADMIN_ADDR="<dry-run>"
else
  ADMIN_ADDR=$(stellar keys address "$ACCOUNT" --network "$NETWORK")
fi
echo "Admin address: $ADMIN_ADDR"

run stellar contract invoke \
  --id "$CONTRACT_ID" \
  --source "$ACCOUNT" \
  --network "$NETWORK" \
  -- initialize \
  --admin "$ADMIN_ADDR"

echo "✅ Contract initialized"
echo ""

if [ "$DRY_RUN" = false ]; then
  # Verify the admin was set, and that the deployer is in the admin list (#212).
  echo "🔍 Verifying admin..."
  ADMINS=$(stellar contract invoke \
    --id "$CONTRACT_ID" \
    --source "$ACCOUNT" \
    --network "$NETWORK" \
    -- get_admins)

  if [ -z "$ADMINS" ]; then
    echo "❌ Error: get_admins returned no admins. Contract may not be initialized."
    exit 1
  fi

  # Confirm the deployer's address is actually in the returned admin list.
  if ! echo "$ADMINS" | grep -qF "$ADMIN_ADDR"; then
    echo "❌ Error: deployer address $ADMIN_ADDR is not in the on-chain admin list."
    echo "   Returned admins: $ADMINS"
    exit 1
  fi

  echo "✅ Admins: $ADMINS"
  echo ""

  # Fetch the on-chain WASM and compare its hash with the local artifact (#213).
  echo "🔍 Verifying on-chain WASM hash..."
  LOCAL_WASM_HASH=$(sha256sum "$WASM_FILE" | cut -d' ' -f1)
  ONCHAIN_WASM=$(stellar contract fetch \
    --id "$CONTRACT_ID" \
    --network "$NETWORK" \
    --out /tmp/complyrail_onchain.wasm 2>/dev/null && echo "ok" || echo "")

  if [ -n "$ONCHAIN_WASM" ] && [ -f /tmp/complyrail_onchain.wasm ]; then
    ONCHAIN_WASM_HASH=$(sha256sum /tmp/complyrail_onchain.wasm | cut -d' ' -f1)
    rm -f /tmp/complyrail_onchain.wasm
    if [ "$LOCAL_WASM_HASH" != "$ONCHAIN_WASM_HASH" ]; then
      echo "❌ Error: on-chain WASM hash does not match the local artifact."
      echo "   Local  hash: $LOCAL_WASM_HASH"
      echo "   On-chain hash: $ONCHAIN_WASM_HASH"
      exit 1
    fi
    echo "✅ On-chain WASM matches local artifact (sha256: $ONCHAIN_WASM_HASH)"
  else
    echo "⚠️  Could not fetch on-chain WASM for comparison; recording local hash only."
    ONCHAIN_WASM_HASH="<unavailable>"
  fi
  echo ""

  # Refuse to overwrite an existing deployment record that has a contract ID (#211).
  # Pass --force to overwrite intentionally.
  echo "💾 Recording deployment..."
  DEPLOYMENTS_DIR="deployments"
  mkdir -p "$DEPLOYMENTS_DIR"
  DEPLOYMENT_FILE="$DEPLOYMENTS_DIR/$NETWORK.json"

  if [ -f "$DEPLOYMENT_FILE" ]; then
    EXISTING_ID=$(python3 -c "import json,sys; d=json.load(open('$DEPLOYMENT_FILE')); print(d.get('contractId',''))" 2>/dev/null || \
                  grep -oE '"contractId"\s*:\s*"[^"]+"' "$DEPLOYMENT_FILE" | grep -oE '"[^"]+"\s*$' | tr -d '" ' || true)
    if [ -n "$EXISTING_ID" ] && [ "$EXISTING_ID" != "" ]; then
      if [ "$FORCE" != true ]; then
        echo "❌ Error: $DEPLOYMENT_FILE already records contract ID $EXISTING_ID."
        echo "   Pass --force to overwrite, or delete the file manually."
        exit 1
      else
        echo "⚠️  --force passed: overwriting existing deployment record for $EXISTING_ID."
      fi
    fi
  fi

  GIT_COMMIT=$(git rev-parse HEAD 2>/dev/null || echo "unknown")
  DEPLOYED_AT=$(date -u +"%Y-%m-%dT%H:%M:%SZ")

  # rpcUrl and networkPassphrase record the endpoint and passphrase this run
  # actually used (#279), so a record can be checked against its network.
  cat > "$DEPLOYMENT_FILE" <<JSON
{
  "network": "$NETWORK",
  "rpcUrl": "$SOROBAN_RPC_URL",
  "networkPassphrase": "$SOROBAN_NETWORK_PASSPHRASE",
  "contractId": "$CONTRACT_ID",
  "admin": "$ADMIN_ADDR",
  "localWasmHash": "$LOCAL_WASM_HASH",
  "onChainWasmHash": "$ONCHAIN_WASM_HASH",
  "commit": "$GIT_COMMIT",
  "deployedAt": "$DEPLOYED_AT"
}
JSON

  echo "✅ Deployment recorded in $DEPLOYMENT_FILE"
  echo ""
fi

echo "🎉 Deployment complete!"
echo ""
echo "Next steps:"
echo "1. Verify contract: https://stellar.expert/explorer/$NETWORK/contract/$CONTRACT_ID"
echo "2. Register VASPs: ./interact.sh $NETWORK register-vasp"
echo "3. Test payments: ./interact.sh $NETWORK submit-payment"
