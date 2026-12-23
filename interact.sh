#!/bin/bash
set -e

# ComplyRail Contracts Interaction Script
# Usage: ./interact.sh [testnet|public|local] [action] [args...] [--mainnet] [--dry-run] [--yes]

usage() {
  echo "Usage: ./interact.sh [testnet|public|local] [action] [args...] [--mainnet] [--dry-run] [--yes]"
  echo ""
  echo "Environment:"
  echo "  CONTRACT_ID - Contract ID to interact with (required)"
  echo "  SIGNER      - Stellar identity name used to sign (required)"
  echo ""
  echo "Flags:"
  echo "  --mainnet   - Required for the public network"
  echo "  --dry-run   - Print stellar commands instead of executing them"
  echo "  --yes       - Skip the confirmation prompt for public actions"
  echo ""
  echo "Networks:"
  echo "  testnet - Stellar testnet"
  echo "  public  - Stellar public network (requires --mainnet)"
  echo "  local   - Local quickstart network (http://localhost:8000/soroban/rpc)"
  echo ""
  echo "Actions:"
  echo "  initialize <admin>"
  echo "      Initialize the contract with an admin"
  echo "  status"
  echo "      Get contract info (admins and registered VASPs)"
  echo ""
  echo "  register-vasp <caller> <vasp> <name> <jurisdiction> <public_key> <expiry_days>"
  echo "      Register a VASP. public_key must be 64 hex characters."
  echo "      expiry_days must be a positive integer (1-3650)."
  echo ""
  echo "  submit-payment <from_vasp> <to_vasp> <beneficiary> <asset> <amount>"
  echo "      Submit a payment. amount must be a positive integer (> 0)."
  echo ""
  echo "  get-threshold <asset> <jurisdiction>"
  echo "      Get the compliance threshold for an asset/jurisdiction pair."
  echo ""
  echo "  set-threshold <asset> <jurisdiction> <amount>"
  echo "      Set the compliance threshold. amount must be a non-negative integer (>= 0)."
  echo ""
  echo "  attest --payment-id <id>"
  echo "      Attest a pending payment."
  echo ""
  echo "  release --payment-id <id>"
  echo "      Release a held payment."
  echo ""
  echo "  reject --payment-id <id>"
  echo "      Reject a pending payment."
  echo ""
  echo "  reclaim --payment-id <id>"
  echo "      Reclaim an uncompleted payment."
  echo ""
  echo "  renewal --payment-id <id>"
  echo "      Submit a renewal for a payment."
  echo ""
  echo "  update-vasp-status --vasp-address <address> --status <status>"
  echo "      Update the status of a registered VASP."
  echo ""
  echo "All address arguments are validated as Stellar strkeys (format + CRC16 checksum)."
  echo ""
  echo "Examples:"
  echo "  ./interact.sh testnet status"
  echo "  ./interact.sh local initialize <admin>"
  echo "  ./interact.sh testnet register-vasp <caller> <vasp> \"Acme Corp\" US <public_key> 365"
  echo "  ./interact.sh testnet submit-payment <from_vasp> <to_vasp> <beneficiary> <asset> 5000"
  echo "  ./interact.sh --dry-run public set-threshold <asset> US 100000 --mainnet"
  echo "  ./interact.sh testnet attest --payment-id abc123"
  echo "  ./interact.sh testnet release --payment-id abc123"
  echo "  ./interact.sh testnet reject --payment-id abc123"
  echo "  ./interact.sh testnet reclaim --payment-id abc123"
  echo "  ./interact.sh testnet renewal --payment-id abc123"
  echo "  ./interact.sh testnet update-vasp-status --vasp-address G... --status active"
}

# Parse flags out of the positional arguments.
# Unknown flags are rejected (#252): silently treating a misspelled flag
# (e.g. --dryrun) as a positional argument made the action run live instead
# of as a dry run. Action-level option names (--payment-id, --vasp-address,
# --status) are passed through as positional tokens for their handlers below.
DRY_RUN=false
ASSUME_YES=false
MAINNET_FLAG=false
POSITIONAL=()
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
    --payment-id|--vasp-address|--status)
      POSITIONAL+=("$arg")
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

NETWORK="${POSITIONAL[0]:-testnet}"
ACTION="${POSITIONAL[1]:-status}"

# Reject unknown actions and extra positional arguments (#252). Missing
# arguments are still reported per-argument by require_arg below, but too
# many arguments used to be silently ignored.
case "$ACTION" in
  initialize)
    EXPECTED_ARGS=1
    ;;
  status)
    EXPECTED_ARGS=0
    ;;
  register-vasp)
    EXPECTED_ARGS=6
    ;;
  submit-payment)
    EXPECTED_ARGS=5
    ;;
  get-threshold)
    EXPECTED_ARGS=2
    ;;
  set-threshold)
    EXPECTED_ARGS=3
    ;;
  # --payment-id <id>
  attest|release|reject|reclaim|renewal)
    EXPECTED_ARGS=2
    ;;
  # --vasp-address <address> --status <status>
  update-vasp-status)
    EXPECTED_ARGS=4
    ;;
  *)
    echo "❌ Error: unknown action '$ACTION'"
    usage
    exit 1
    ;;
esac
GIVEN_ARGS=$(( ${#POSITIONAL[@]} - 2 ))
if [ "$GIVEN_ARGS" -gt "$EXPECTED_ARGS" ]; then
  echo "❌ Error: too many arguments for action '$ACTION' (expected at most $EXPECTED_ARGS action argument(s), got $GIVEN_ARGS)"
  usage
  exit 1
fi

# Validate network argument (fail closed)
case "$NETWORK" in
  testnet)
    ;;
  local)
    ;;
  public)
    if [ "$MAINNET_FLAG" != true ]; then
      echo "❌ Error: 'public' requires an explicit --mainnet flag"
      echo "Run: ./interact.sh public <action> [args...] --mainnet"
      exit 1
    fi
    ;;
  *)
    echo "❌ Error: invalid network '$NETWORK'"
    echo "Accepted values: testnet, public, local"
    exit 1
    ;;
esac

if [ -z "$CONTRACT_ID" ]; then
  echo "❌ Error: CONTRACT_ID not set"
  echo "Run: export CONTRACT_ID=<your-contract-id>"
  exit 1
fi

# Require an explicit signer identity
if [ -z "$SIGNER" ]; then
  echo "❌ Error: SIGNER not set"
  echo "Run: export SIGNER=<stellar identity name>"
  exit 1
fi

if [ "$DRY_RUN" = false ]; then
  # Check Stellar CLI is available (a dry run does not call it)
  if ! command -v stellar >/dev/null 2>&1; then
    echo "❌ Error: stellar CLI not found"
    echo "Install it from https://developers.stellar.org/docs/tools/developer-tools/cli/stellar-cli"
    exit 1
  fi
  echo "🔧 $(stellar --version)"

  if ! stellar keys address "$SIGNER" >/dev/null 2>&1; then
    echo "❌ Error: signer identity '$SIGNER' does not exist"
    echo "Create it with: stellar keys generate $SIGNER"
    exit 1
  fi
fi

# Validate a Stellar strkey by its format and CRC16-XModem checksum.
# Usage: validate_strkey <value> <expected-kind: account|contract|address> <arg-name>
validate_strkey() {
  local value="$1"
  local kind="$2"
  local name="$3"

  if [ -z "$value" ]; then
    echo "❌ Error: missing required argument: $name"
    exit 1
  fi

  case "$kind" in
    account)
      if ! [[ "$value" =~ ^G[A-Z2-7]{55}$ ]]; then
        echo "❌ Error: '$value' is not a valid account strkey ($name)"
        exit 1
      fi
      ;;
    contract)
      if ! [[ "$value" =~ ^C[A-Z2-7]{55}$ ]]; then
        echo "❌ Error: '$value' is not a valid contract strkey ($name)"
        exit 1
      fi
      ;;
    address)
      if ! [[ "$value" =~ ^[GC][A-Z2-7]{55}$ ]]; then
        echo "❌ Error: '$value' is not a valid account or contract strkey ($name)"
        exit 1
      fi
      ;;
    *)
      echo "❌ Error: unknown strkey kind '$kind'"
      exit 1
      ;;
  esac

  # Verify CRC16-XModem checksum (polynomial 0x1021, init 0x0000, no reflection).
  # The strkey is base32-encoded (no padding); the last 2 bytes of the decoded
  # payload are the checksum of all preceding bytes in little-endian order.
  if ! python3 - "$value" <<'PYEOF'
import sys, base64

def crc16_xmodem(data):
    crc = 0x0000
    for byte in data:
        crc ^= byte << 8
        for _ in range(8):
            if crc & 0x8000:
                crc = (crc << 1) ^ 0x1021
            else:
                crc <<= 1
            crc &= 0xFFFF
    return crc

strkey = sys.argv[1]
# Base32 without padding: pad to a multiple of 8 chars
padding = (8 - len(strkey) % 8) % 8
decoded = base64.b32decode(strkey + '=' * padding)
payload = decoded[:-2]
checksum_bytes = decoded[-2:]
expected = crc16_xmodem(payload)
actual = checksum_bytes[0] | (checksum_bytes[1] << 8)  # little-endian
sys.exit(0 if expected == actual else 1)
PYEOF
  then
    echo "❌ Error: '$value' has an invalid CRC16 checksum ($name)"
    exit 1
  fi
}

# Require a non-empty argument. Usage: require_arg <value> <arg-name>
require_arg() {
  if [ -z "$1" ]; then
    echo "❌ Error: missing required argument: $2"
    exit 1
  fi
}

validate_strkey "$CONTRACT_ID" contract CONTRACT_ID

# Set network
case "$NETWORK" in
  testnet)
    export SOROBAN_RPC_URL="https://soroban-testnet.stellar.org"
    export SOROBAN_NETWORK_PASSPHRASE="Test SDF Network ; September 2015"
    ;;
  local)
    # Stellar quickstart local network values.
    export SOROBAN_RPC_URL="http://localhost:8000/soroban/rpc"
    export SOROBAN_NETWORK_PASSPHRASE="Standalone Network ; February 2017"
    ;;
  *)
    export SOROBAN_RPC_URL="https://soroban.stellar.org"
    export SOROBAN_NETWORK_PASSPHRASE="Public Global Stellar Network ; September 2015"
    ;;
esac

echo "📋 Contract: $CONTRACT_ID"
echo "🌐 Network: $NETWORK"
echo "🔑 Signer: $SIGNER"
if [ "$DRY_RUN" = true ]; then
  echo "🧪 Dry run: commands will be printed, not executed"
fi
echo ""

# Confirmation prompt before irreversible public (mainnet) actions
if [ "$NETWORK" = "public" ]; then
  case "$ACTION" in
    status|get-threshold)
      # Read-only actions do not mutate on-chain state
      ;;
    *)
      echo "⚠️  WARNING: You are about to perform an action on the PUBLIC (mainnet) network."
      echo "📋 Contract ID: $CONTRACT_ID"
      echo "👤 Signer: $SIGNER"
      echo "🎬 Action: $ACTION"
      echo ""
      if [ "$ASSUME_YES" = true ]; then
        echo "✅ --yes passed, skipping confirmation"
      else
        printf "Type 'public' to confirm: "
        read -r CONFIRMATION
        if [ "$CONFIRMATION" != "public" ]; then
          echo "❌ Confirmation failed (got '$CONFIRMATION'). Aborting."
          exit 1
        fi
      fi
      echo ""
      ;;
  esac
fi

# Run a stellar command, or just print it in dry-run mode
run_stellar() {
  if [ "$DRY_RUN" = true ]; then
    echo "[dry-run] stellar $*"
  else
    stellar "$@"
  fi
}

case "$ACTION" in
  initialize)
    ADMIN="${POSITIONAL[2]}"

    require_arg "$ADMIN" "admin"
    validate_strkey "$ADMIN" account admin

    echo "Initializing contract..."
    echo "Admin: $ADMIN"

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- initialize \
      --admin "$ADMIN"

    echo "✅ Contract initialized"
    ;;

  status)
    echo "Getting contract status..."
    echo ""
    echo "👤 Admins:"
    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- get_admins
    echo ""
    echo "🧊 Registry frozen:"
    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- is_registry_frozen
    echo ""
    echo "🔢 Approval threshold:"
    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- get_approval_threshold
    echo ""
    echo "🏦 Registered VASPs:"
    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- list_vasps
    ;;

  register-vasp)
    CALLER="${POSITIONAL[2]}"
    VASP="${POSITIONAL[3]}"
    NAME="${POSITIONAL[4]}"
    JURISDICTION="${POSITIONAL[5]}"
    PUBLIC_KEY="${POSITIONAL[6]}"
    EXPIRY_DAYS="${POSITIONAL[7]}"

    require_arg "$CALLER" "caller"
    require_arg "$VASP" "vasp"
    require_arg "$NAME" "name"
    require_arg "$JURISDICTION" "jurisdiction"
    require_arg "$PUBLIC_KEY" "public_key"
    require_arg "$EXPIRY_DAYS" "expiry_days"

    validate_strkey "$CALLER" account caller
    validate_strkey "$VASP" address vasp

    # #217 — PUBLIC_KEY must be exactly 64 hex characters
    if ! [[ "$PUBLIC_KEY" =~ ^[0-9a-fA-F]{64}$ ]]; then
      echo "❌ Error: public_key must be exactly 64 hex characters (got '${#PUBLIC_KEY}' characters)"
      exit 1
    fi

    # #275 — expiry_days must be a positive integer within the contract's
    # MAX_EXPIRY_DAYS limit, so bad values fail before a transaction is sent.
    if ! [[ "$EXPIRY_DAYS" =~ ^[0-9]+$ ]]; then
      echo "❌ Error: expiry_days must be a positive integer greater than 0 (got '$EXPIRY_DAYS')"
      exit 1
    fi
    if [ "${#EXPIRY_DAYS}" -gt 4 ] || [ "$EXPIRY_DAYS" -gt 3650 ]; then
      echo "❌ Error: expiry_days must be at most 3650 (MAX_EXPIRY_DAYS) (got '$EXPIRY_DAYS')"
      exit 1
    fi
    if [ "$EXPIRY_DAYS" -le 0 ]; then
      echo "❌ Error: expiry_days must be a positive integer greater than 0 (got '$EXPIRY_DAYS')"
      exit 1
    fi

    echo "Registering VASP..."
    echo "Caller: $CALLER"
    echo "VASP: $VASP"
    echo "Name: $NAME"
    echo "Jurisdiction: $JURISDICTION"
    echo "Public key: $PUBLIC_KEY"
    echo "Expiry days: $EXPIRY_DAYS"

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- register_vasp \
      --caller "$CALLER" \
      --vasp "$VASP" \
      --name "$NAME" \
      --jurisdiction "$JURISDICTION" \
      --public_key "$PUBLIC_KEY" \
      --expiry_days "$EXPIRY_DAYS"

    echo "✅ VASP registered"
    ;;

  submit-payment)
    FROM_VASP="${POSITIONAL[2]}"
    TO_VASP="${POSITIONAL[3]}"
    BENEFICIARY="${POSITIONAL[4]}"
    ASSET="${POSITIONAL[5]}"
    AMOUNT="${POSITIONAL[6]}"

    require_arg "$FROM_VASP" "from_vasp"
    require_arg "$TO_VASP" "to_vasp"
    require_arg "$BENEFICIARY" "beneficiary"
    require_arg "$ASSET" "asset"
    require_arg "$AMOUNT" "amount"

    validate_strkey "$FROM_VASP" address from_vasp
    validate_strkey "$TO_VASP" address to_vasp
    validate_strkey "$BENEFICIARY" account beneficiary
    validate_strkey "$ASSET" contract asset

    # #218 — amount must be a positive integer (> 0)
    if ! [[ "$AMOUNT" =~ ^[0-9]+$ ]] || [ "$AMOUNT" -le 0 ]; then
      echo "❌ Error: amount must be a positive integer greater than 0 (got '$AMOUNT')"
      exit 1
    fi

    echo "Submitting payment..."
    echo "From: $FROM_VASP"
    echo "To: $TO_VASP"
    echo "Beneficiary: $BENEFICIARY"
    echo "Asset: $ASSET"
    echo "Amount: $AMOUNT"

    PAYMENT_ID_OUTPUT=$(run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- submit_payment \
      --from_vasp "$FROM_VASP" \
      --to_vasp "$TO_VASP" \
      --beneficiary "$BENEFICIARY" \
      --asset "$ASSET" \
      --amount "$AMOUNT")

    echo "🧾 Payment id: $PAYMENT_ID_OUTPUT"

    echo "✅ Payment submitted"
    ;;

  get-threshold)
    ASSET="${POSITIONAL[2]}"
    JURISDICTION="${POSITIONAL[3]}"

    require_arg "$ASSET" "asset"
    require_arg "$JURISDICTION" "jurisdiction"
    validate_strkey "$ASSET" contract asset

    echo "Getting threshold..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- get_threshold \
      --asset "$ASSET" \
      --jurisdiction "$JURISDICTION"
    ;;

  set-threshold)
    ASSET="${POSITIONAL[2]}"
    JURISDICTION="${POSITIONAL[3]}"
    AMOUNT="${POSITIONAL[4]}"

    require_arg "$ASSET" "asset"
    require_arg "$JURISDICTION" "jurisdiction"
    require_arg "$AMOUNT" "amount"
    validate_strkey "$ASSET" contract asset

    # #218 — amount must be a non-negative integer (>= 0)
    if ! [[ "$AMOUNT" =~ ^[0-9]+$ ]]; then
      echo "❌ Error: amount must be a non-negative integer (got '$AMOUNT')"
      exit 1
    fi

    echo "Setting threshold..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- set_threshold \
      --asset "$ASSET" \
      --jurisdiction "$JURISDICTION" \
      --amount "$AMOUNT"

    echo "✅ Threshold set"
    ;;

  attest)
    PAYMENT_ID=""
    i=2
    while [ $i -lt ${#POSITIONAL[@]} ]; do
      case "${POSITIONAL[$i]}" in
        --payment-id)
          i=$((i+1))
          PAYMENT_ID="${POSITIONAL[$i]}"
          ;;
      esac
      i=$((i+1))
    done

    require_arg "$PAYMENT_ID" "--payment-id"

    echo "Attesting payment '$PAYMENT_ID'..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- attest \
      --payment_id "$PAYMENT_ID"

    echo "✅ Payment attested"
    ;;

  release)
    PAYMENT_ID=""
    i=2
    while [ $i -lt ${#POSITIONAL[@]} ]; do
      case "${POSITIONAL[$i]}" in
        --payment-id)
          i=$((i+1))
          PAYMENT_ID="${POSITIONAL[$i]}"
          ;;
      esac
      i=$((i+1))
    done

    require_arg "$PAYMENT_ID" "--payment-id"

    echo "Releasing payment '$PAYMENT_ID'..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- release \
      --payment_id "$PAYMENT_ID"

    echo "✅ Payment released"
    ;;

  reject)
    PAYMENT_ID=""
    i=2
    while [ $i -lt ${#POSITIONAL[@]} ]; do
      case "${POSITIONAL[$i]}" in
        --payment-id)
          i=$((i+1))
          PAYMENT_ID="${POSITIONAL[$i]}"
          ;;
      esac
      i=$((i+1))
    done

    require_arg "$PAYMENT_ID" "--payment-id"

    echo "Rejecting payment '$PAYMENT_ID'..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- reject \
      --payment_id "$PAYMENT_ID"

    echo "✅ Payment rejected"
    ;;

  reclaim)
    PAYMENT_ID=""
    i=2
    while [ $i -lt ${#POSITIONAL[@]} ]; do
      case "${POSITIONAL[$i]}" in
        --payment-id)
          i=$((i+1))
          PAYMENT_ID="${POSITIONAL[$i]}"
          ;;
      esac
      i=$((i+1))
    done

    require_arg "$PAYMENT_ID" "--payment-id"

    echo "Reclaiming payment '$PAYMENT_ID'..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- reclaim \
      --payment_id "$PAYMENT_ID"

    echo "✅ Payment reclaimed"
    ;;

  renewal)
    PAYMENT_ID=""
    i=2
    while [ $i -lt ${#POSITIONAL[@]} ]; do
      case "${POSITIONAL[$i]}" in
        --payment-id)
          i=$((i+1))
          PAYMENT_ID="${POSITIONAL[$i]}"
          ;;
      esac
      i=$((i+1))
    done

    require_arg "$PAYMENT_ID" "--payment-id"

    echo "Renewing payment '$PAYMENT_ID'..."

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- renewal \
      --payment_id "$PAYMENT_ID"

    echo "✅ Payment renewal submitted"
    ;;

  update-vasp-status)
    VASP_ADDRESS=""
    STATUS=""
    i=2
    while [ $i -lt ${#POSITIONAL[@]} ]; do
      case "${POSITIONAL[$i]}" in
        --vasp-address)
          i=$((i+1))
          VASP_ADDRESS="${POSITIONAL[$i]}"
          ;;
        --status)
          i=$((i+1))
          STATUS="${POSITIONAL[$i]}"
          ;;
      esac
      i=$((i+1))
    done

    validate_strkey "$VASP_ADDRESS" address --vasp-address
    require_arg "$STATUS" "--status"

    echo "Updating VASP status..."
    echo "VASP address: $VASP_ADDRESS"
    echo "Status: $STATUS"

    run_stellar contract invoke \
      --id "$CONTRACT_ID" \
      --source "$SIGNER" \
      --network "$NETWORK" \
      -- update_vasp_status \
      --vasp "$VASP_ADDRESS" \
      --status "$STATUS"

    echo "✅ VASP status updated"
    ;;

  *)
    usage
    exit 1
    ;;
esac
