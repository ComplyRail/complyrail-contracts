# Behaviour tests for deploy.sh and interact.sh (#253).
#
# shellcheck already covers syntax and common pitfalls in CI; these tests cover
# what shellcheck cannot: argument parsing, mainnet gating and dry-run output.
# They run in the CI lint job alongside shellcheck and need no network, no
# stellar CLI and no Docker: every invocation either fails during validation or
# runs with --dry-run.

REPO_ROOT="$(cd "$(dirname "${BATS_TEST_FILENAME}")/.." && pwd)"
DEPLOY="$REPO_ROOT/deploy.sh"
INTERACT="$REPO_ROOT/interact.sh"

# Placeholder strkeys with valid format and CRC16 checksums, so the scripts'
# fail-closed validation accepts them. Nothing is ever sent to a network.
CONTRACT_ID="CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAABSC4"
G_ADMIN="GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF"

setup() {
  export CONTRACT_ID
  export SIGNER="bats"
  chmod +x "$DEPLOY" "$INTERACT"
}

# --------------------------------------------------------------------------
# deploy.sh: argument parsing
# --------------------------------------------------------------------------

@test "deploy.sh rejects an unknown flag" {
  run "$DEPLOY" testnet --dryrun
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "unknown flag '--dryrun'"
}

@test "deploy.sh rejects an unknown flag mixed with valid ones" {
  run "$DEPLOY" testnet --yes --dry-run --mainnett
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "unknown flag '--mainnett'"
}

@test "deploy.sh rejects too many positional arguments" {
  run "$DEPLOY" testnet alice extra --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "too many positional arguments"
}

@test "deploy.sh rejects an unknown network" {
  run "$DEPLOY" devnet --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "Unknown network 'devnet'"
}

# --------------------------------------------------------------------------
# deploy.sh: mainnet gating and dry-run output
# --------------------------------------------------------------------------

@test "deploy.sh refuses the public network without --mainnet" {
  run "$DEPLOY" public --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "requires the explicit --mainnet flag"
}

@test "deploy.sh dry-run prints commands instead of deploying" {
  run "$DEPLOY" testnet --yes --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q "\[dry-run\] stellar contract deploy"
  printf '%s' "$output" | grep -q "Mode: dry-run"
}

@test "deploy.sh public network with --mainnet and --yes reaches the dry-run deploy" {
  run "$DEPLOY" public --mainnet --yes --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q "\[dry-run\] stellar contract deploy --wasm .* --network public"
}

@test "deploy.sh works when run from another working directory (#278)" {
  local other
  other="$(mktemp -d)"
  run bash -c 'cd "$1" && "$2" testnet --yes --dry-run' _ "$other" "$DEPLOY"
  rm -rf "$other"
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q "\[dry-run\] stellar contract deploy"
  # The Docker mount must point at the repository, not the caller's directory.
  if command -v docker >/dev/null 2>&1; then
    printf '%s' "$output" | grep -Fq -- "-v $REPO_ROOT:/workspace"
  fi
}

# --------------------------------------------------------------------------
# interact.sh: argument parsing
# --------------------------------------------------------------------------

@test "interact.sh rejects an unknown flag" {
  run "$INTERACT" testnet status --dryrun
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "unknown flag '--dryrun'"
}

@test "interact.sh rejects an unknown action" {
  run "$INTERACT" testnet frobnicate --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "unknown action 'frobnicate'"
}

@test "interact.sh rejects too many positional arguments for status" {
  run "$INTERACT" testnet status extra --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "too many arguments for action 'status'"
}

@test "interact.sh rejects too many positional arguments for set-threshold" {
  run "$INTERACT" testnet set-threshold "$CONTRACT_ID" US 100000 extra --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "too many arguments for action 'set-threshold'"
}

@test "interact.sh rejects a too-short CONTRACT_ID strkey" {
  CONTRACT_ID="CNOTASTRKEY"
  export CONTRACT_ID
  run "$INTERACT" testnet status --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "not a valid contract strkey"
}

@test "interact.sh rejects a CONTRACT_ID with a broken CRC16 checksum" {
  CONTRACT_ID="CAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAB"
  export CONTRACT_ID
  run "$INTERACT" testnet status --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "invalid CRC16 checksum"
}

@test "interact.sh requires CONTRACT_ID to be set" {
  run env -u CONTRACT_ID SIGNER="$SIGNER" "$INTERACT" testnet status --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "CONTRACT_ID not set"
}

@test "interact.sh requires SIGNER to be set" {
  run env -u SIGNER CONTRACT_ID="$CONTRACT_ID" "$INTERACT" testnet status --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "SIGNER not set"
}

@test "interact.sh rejects an unknown network" {
  run "$INTERACT" devnet status --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "invalid network 'devnet'"
}

# --------------------------------------------------------------------------
# interact.sh: mainnet gating and dry-run output
# --------------------------------------------------------------------------

@test "interact.sh refuses the public network without --mainnet" {
  run "$INTERACT" public status --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "'public' requires an explicit --mainnet flag"
}

@test "interact.sh accepts the public network with --mainnet in dry-run" {
  run "$INTERACT" public status --mainnet --yes --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q "\[dry-run\] stellar contract invoke"
}

@test "interact.sh dry-run prints the status invocations instead of running them" {
  run "$INTERACT" testnet status --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q "\[dry-run\] stellar contract invoke"
  printf '%s' "$output" | grep -q -- "-- get_admins"
  printf '%s' "$output" | grep -q -- "-- list_vasps"
}

@test "interact.sh dry-run prints the initialize invocation with the given admin" {
  run "$INTERACT" testnet initialize "$G_ADMIN" --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q -- "-- initialize"
  printf '%s' "$output" | grep -Fq -- "--admin $G_ADMIN"
}

@test "interact.sh dry-run prints the set-threshold invocation" {
  run "$INTERACT" testnet set-threshold "$CONTRACT_ID" US 100000 --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q "\[dry-run\] stellar contract invoke"
  printf '%s' "$output" | grep -Fq -- "--amount 100000"
}

# --------------------------------------------------------------------------
# #275: register-vasp validates expiry_days before sending a transaction
# --------------------------------------------------------------------------

@test "interact.sh register-vasp dry-run prints the invocation for a valid expiry_days" {
  run "$INTERACT" testnet register-vasp "$G_ADMIN" "$G_ADMIN" "Acme" US \
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" 365 --dry-run
  [ "$status" -eq 0 ]
  printf '%s' "$output" | grep -q -- "-- register_vasp"
  printf '%s' "$output" | grep -Fq -- "--expiry_days 365"
}

@test "interact.sh register-vasp rejects a non-numeric expiry_days" {
  run "$INTERACT" testnet register-vasp "$G_ADMIN" "$G_ADMIN" "Acme" US \
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" 30d --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "expiry_days must be a positive integer"
}

@test "interact.sh register-vasp rejects a negative expiry_days" {
  run "$INTERACT" testnet register-vasp "$G_ADMIN" "$G_ADMIN" "Acme" US \
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" -1 --dry-run
  [ "$status" -ne 0 ]
  if printf '%s' "$output" | grep -q "\[dry-run\]"; then
    return 1
  fi
}

@test "interact.sh register-vasp rejects a zero expiry_days" {
  run "$INTERACT" testnet register-vasp "$G_ADMIN" "$G_ADMIN" "Acme" US \
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" 0 --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "expiry_days must be a positive integer"
}

@test "interact.sh register-vasp rejects an expiry_days above MAX_EXPIRY_DAYS" {
  run "$INTERACT" testnet register-vasp "$G_ADMIN" "$G_ADMIN" "Acme" US \
    "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f" 3651 --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "expiry_days must be at most 3650"
}

# --------------------------------------------------------------------------
# #252 regression: a misspelled --dry-run must fail instead of running live
# --------------------------------------------------------------------------

@test "interact.sh fails on a misspelled --dry-run flag instead of running live" {
  run "$INTERACT" testnet set-threshold "$CONTRACT_ID" US 100000 --dryrun
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "unknown flag '--dryrun'"
  if printf '%s' "$output" | grep -q "\[dry-run\]"; then
    return 1
  fi
}

@test "deploy.sh fails on a misspelled --yes flag instead of proceeding" {
  run "$DEPLOY" testnet --yess --dry-run
  [ "$status" -ne 0 ]
  printf '%s' "$output" | grep -q "unknown flag '--yess'"
}
