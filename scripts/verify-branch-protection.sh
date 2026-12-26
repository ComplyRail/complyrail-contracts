#!/usr/bin/env bash
set -euo pipefail

: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY must be set to owner/repository}"

branch="${BRANCH_NAME:-main}"
protection="$(gh api "repos/${GITHUB_REPOSITORY}/branches/${branch}/protection")"

failures=()

expect_true() {
  local label="$1"
  local query="$2"
  if ! jq -e "${query} == true" <<<"${protection}" >/dev/null; then
    failures+=("${label} must be enabled")
  fi
}

expect_false() {
  local label="$1"
  local query="$2"
  if ! jq -e "${query} == false" <<<"${protection}" >/dev/null; then
    failures+=("${label} must be disabled")
  fi
}

expect_true "Code-owner review requirement" \
  '.required_pull_request_reviews.require_code_owner_reviews'
expect_true "Stale-review dismissal" \
  '.required_pull_request_reviews.dismiss_stale_reviews'
expect_true "Administrator enforcement" '.enforce_admins.enabled'
expect_true "Strict required status checks" '.required_status_checks.strict'
expect_false "Force pushes" '.allow_force_pushes.enabled'
expect_false "Branch deletion" '.allow_deletions.enabled'

if ! jq -e \
  '.required_pull_request_reviews.required_approving_review_count >= 1' \
  <<<"${protection}" >/dev/null; then
  failures+=("At least one approving review must be required")
fi

required_checks=(
  build
  lint
  lockfile
  reproducible-build
  wasm-size
  docker-build
  sdk-version
  event-schema
  shellcheck
  smoke-test
  smoke
)

for check in "${required_checks[@]}"; do
  if ! jq -e --arg check "${check}" \
    '(.required_status_checks.checks // []) | any(.context == $check)' \
    <<<"${protection}" >/dev/null; then
    failures+=("Required status check missing: ${check}")
  fi
done

if ((${#failures[@]} > 0)); then
  printf 'Branch protection verification failed for %s/%s:\n' "${GITHUB_REPOSITORY}" "${branch}" >&2
  printf ' - %s\n' "${failures[@]}" >&2
  exit 1
fi

printf 'Branch protection verification passed for %s/%s.\n' "${GITHUB_REPOSITORY}" "${branch}"
