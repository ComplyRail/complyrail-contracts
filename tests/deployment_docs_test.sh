#!/usr/bin/env bash
# The grep/sed patterns below intentionally match literal $(pwd) and $DEPLOYMENT_FILE.
# shellcheck disable=SC2016
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEPLOYMENT_DOC="$ROOT_DIR/DEPLOYMENT.md"
DEPLOY_SCRIPT="$ROOT_DIR/deploy.sh"
TESTNET_TEMPLATE="$ROOT_DIR/deployments/testnet.json"

case "${1:-}" in
  281)
    if grep -Eq 'curl[^\n]*https://sh\.rustup\.rs[^\n]*\|[[:space:]]*sh' "$DEPLOYMENT_DOC"; then
      echo "DEPLOYMENT.md must not pipe the rustup installer directly into a shell" >&2
      exit 1
    fi
    ;;
  282)
    # shellcheck disable=SC2016 # fixed literal text to search for
    count=$(grep -F -c 'docker run --rm -v "$(pwd)":/workspace complyrail-build:latest' "$DEPLOYMENT_DOC" || true)
    if [[ "$count" -ne 2 ]]; then
      echo "Expected both Docker commands to quote the current working directory" >&2
      exit 1
    fi
    ;;
  283)
    if grep -Eq 'SOROBAN_ACCOUNT_ID' "$DEPLOYMENT_DOC"; then
      echo "DEPLOYMENT.md must not document the unused SOROBAN_ACCOUNT_ID variable" >&2
      exit 1
    fi
    ;;
  284)
    template_fields=$(jq -r 'keys | sort | join(" ")' "$TESTNET_TEMPLATE")
    # shellcheck disable=SC2016 # sed pattern contains literal dollar signs
    output_fields=$(sed -n '/cat > "\$DEPLOYMENT_FILE" <<JSON/,/^JSON$/p' "$DEPLOY_SCRIPT" \
      | sed -n 's/^[[:space:]]*"\([^"]*\)".*/\1/p' | sort | tr '\n' ' ' | sed 's/ $//')
    if [[ "$template_fields" != "$output_fields" ]]; then
      echo "testnet.json and deploy.sh must write the same deployment fields" >&2
      echo "Template: $template_fields" >&2
      echo "Script:   $output_fields" >&2
      exit 1
    fi
    ;;
  279)
    record=$(sed -n '/cat > "\$DEPLOYMENT_FILE" <<JSON/,/^JSON$/p' "$DEPLOY_SCRIPT")
    if ! grep -Fq '"rpcUrl": "$SOROBAN_RPC_URL"' <<<"$record"; then
      echo "deploy.sh must record the RPC URL it used as rpcUrl" >&2
      exit 1
    fi
    if ! grep -Fq '"networkPassphrase": "$SOROBAN_NETWORK_PASSPHRASE"' <<<"$record"; then
      echo "deploy.sh must record the network passphrase it used as networkPassphrase" >&2
      exit 1
    fi
    ;;
  *)
    echo "Usage: $0 {279|281|282|283|284}" >&2
    exit 2
    ;;
esac
