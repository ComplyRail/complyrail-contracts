#!/usr/bin/env bash
# Verifies that EVENT_SCHEMA.md stays in sync with src/lib.rs (#227-#230).
#
# Two checks, both directions:
#   1. Panic messages: every assert!/panic!/expect() string literal in
#      src/lib.rs has a row in EVENT_SCHEMA.md's "Panic messages" table, and
#      every row corresponds to a literal the code still contains.
#   2. Event topics: every topic published via env.events().publish(...) in
#      src/lib.rs has a section in EVENT_SCHEMA.md's Events list, and every
#      documented section corresponds to a topic the code still publishes.
#
# Quote and backslash characters are stripped from both sides before
# comparing, so the doc can render an escaped quote inside a message (the
# jurisdiction validation message contains (e.g. "US")) without the check
# failing on the escaping difference.
# shellcheck disable=SC1003,SC2016

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SRC="$ROOT_DIR/src/lib.rs"
DOC="$ROOT_DIR/EVENT_SCHEMA.md"

if [ ! -f "$SRC" ]; then
  echo "::error::$SRC not found." >&2
  exit 1
fi
if [ ! -f "$DOC" ]; then
  echo "::error::$DOC not found." >&2
  exit 1
fi

tmp_code_messages="$(mktemp)"
tmp_doc_messages="$(mktemp)"
tmp_code_topics="$(mktemp)"
tmp_doc_topics="$(mktemp)"
trap 'rm -f "$tmp_code_messages" "$tmp_doc_messages" "$tmp_code_topics" "$tmp_doc_topics"' EXIT

# ---------------------------------------------------------------------------
# 1a. Panic messages emitted by the code.
#
# Strip line comments (including doc comments), split the file into
# semicolon-terminated segments, keep only segments that contain an assert!,
# panic!, or expect(, and take the last double-quoted literal of each such
# segment as its panic message. Escaped quotes (\") are removed first so the
# jurisdiction message extracts as one literal instead of being cut in half.
# ---------------------------------------------------------------------------
# The `|| true` guards keep a no-match grep (exit status 1) under
# `set -o pipefail` from aborting the script when a file simply has no
# matching segment or literal.
#
# Comments are stripped per original line first, then the remaining newlines
# are collapsed to spaces and statements are split only on semicolons. That
# keeps a multi-line assert!(...) and its message literal inside one segment,
# instead of letting the message's own line become a segment that no longer
# contains the assert!/expect( marker.
{
  sed -e 's://.*$::' -e 's/\[[0-9]\+u8;[[:space:]]*[0-9]\+\]/ARRAYLITERAL/g' "$SRC" \
    | tr '\n' ' ' \
    | tr ';' '\n' \
    | grep -E 'assert!|panic!|expect\(' \
    | while IFS= read -r segment; do
        msg="$(printf '%s' "$segment" \
          | sed 's/\\"//g' \
          | grep -o '"[^"]*"' \
          | tail -n 1 \
          | tr -d '"' \
          | tr -d "\\\\" || true)"
        if [ -n "$msg" ]; then
          printf '%s\n' "$msg"
        fi
      done
} | sort -u > "$tmp_code_messages" || true

# 1b. Panic messages documented in the panic table.
#
# Rows look like: | `"message"` | functions | trigger |. The capture stops at
# the first column separator, and inner quotes survive because they are not
# pipe characters.
# shellcheck disable=SC2016 # sed pattern contains literal backticks/dollars
awk '/^#+ Panic messages/{f=1;next} /^## /{f=0} f && /^\| `"/{print}' "$DOC" \
  | sed -n 's/^| `"\([^|]*\)"` |.*/\1/p' \
  | tr -d '"\\`' \
  | sed '/^[[:space:]]*$/d' \
  | sort -u > "$tmp_doc_messages"

# ---------------------------------------------------------------------------
# 2a. Event topics published by the code.
#
# Newlines are collapsed first so multi-line publish(...) calls are seen as
# one line, then each publish call's topic symbol is extracted within a
# bounded distance of the "publish(" text, so storage-key symbol_short!
# literals elsewhere in the file are never mistaken for event topics.
# ---------------------------------------------------------------------------
{
  tr '\n' ' ' < "$SRC" \
    | grep -oE 'publish\(.{0,80}symbol_short!\("[a-z_]+"' \
    | sed -e 's/.*symbol_short!(//' -e 's/^"//' -e 's/"$//' || true
  tr '\n' ' ' < "$SRC" \
    | grep -oE 'publish\(.{0,80}Symbol::new\(&env, "[a-z_]+"' \
    | sed -e 's/.*Symbol::new(&env, //' -e 's/^"//' -e 's/"$//' || true
} | sort -u > "$tmp_code_topics"

# 2b. Event topics documented as section headings under "## Events".
# Headings are written as "### `topic`", so the surrounding backticks are
# stripped before comparing with the plain topic names extracted from code.
awk '/^## Events/{f=1;next} /^## /{f=0} f && /^### /{gsub(/`/,"",$2); print $2}' "$DOC" \
  | sort -u > "$tmp_doc_topics"

# ---------------------------------------------------------------------------
# Compare both directions of both checks.
# ---------------------------------------------------------------------------
fail=0

while IFS= read -r msg; do
  if ! grep -Fqx -- "$msg" "$tmp_doc_messages"; then
    echo "::error::src/lib.rs panics with \"$msg\" but EVENT_SCHEMA.md's panic table has no row for it. Update the table in the same commit." >&2
    fail=1
  fi
done < "$tmp_code_messages"

while IFS= read -r msg; do
  if ! grep -Fqx -- "$msg" "$tmp_code_messages"; then
    echo "::error::EVENT_SCHEMA.md documents panic message \"$msg\" but src/lib.rs no longer emits it. Remove or correct the row." >&2
    fail=1
  fi
done < "$tmp_doc_messages"

while IFS= read -r topic; do
  if ! grep -Fqx -- "$topic" "$tmp_doc_topics"; then
    echo "::error::src/lib.rs publishes event topic \"$topic\" but EVENT_SCHEMA.md has no section for it. Document it in the same commit." >&2
    fail=1
  fi
done < "$tmp_code_topics"

while IFS= read -r topic; do
  if ! grep -Fqx -- "$topic" "$tmp_code_topics"; then
    echo "::error::EVENT_SCHEMA.md documents event topic \"$topic\" but src/lib.rs no longer publishes it. Remove or correct the section." >&2
    fail=1
  fi
done < "$tmp_doc_topics"

code_message_count="$(wc -l < "$tmp_code_messages")"
doc_message_count="$(wc -l < "$tmp_doc_messages")"
code_topic_count="$(wc -l < "$tmp_code_topics")"
doc_topic_count="$(wc -l < "$tmp_doc_topics")"
echo "Event schema check: $code_message_count/$doc_message_count panic messages and $code_topic_count/$doc_topic_count event topics matched between src/lib.rs and EVENT_SCHEMA.md."

exit "$fail"
