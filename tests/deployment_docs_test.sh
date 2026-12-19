#!/usr/bin/env bash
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
  *)
    echo "Usage: $0 {281|282|283|284}" >&2
    exit 2
    ;;
esac
