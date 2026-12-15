#!/usr/bin/env bash
set -uo pipefail
base=$1
cd "$(dirname "$0")/../src-tauri" || exit 1
out=$(mktemp -d)
report=${GITHUB_STEP_SUMMARY:-/dev/stdout}

git diff --relative "$base...HEAD" -- src >"$out/changes.diff" || exit 1
limit=${MUTANTS_SECONDS:-1800}
perl -e 'alarm shift; exec @ARGV' "$limit" \
  cargo mutants --in-diff "$out/changes.diff" --output "$out" --no-shuffle --colors never -- --lib
status=$?

count() { cat "$out/mutants.out/$1.txt" 2>/dev/null | wc -l | tr -d ' '; }
{
  echo "## Mutation tests of the changed Rust lines"
  echo
  case $status in
    0 | 2 | 3) [ -d "$out/mutants.out" ] || echo "The changed lines have nothing to mutate." ;;
    142) echo "Stopped after $limit seconds. The result is not complete." ;;
    *) echo "cargo mutants could not run (exit $status). Read the log of this job." ;;
  esac
  echo
  echo "| Caught | Not caught | Timeout | Does not compile |"
  echo "|---|---|---|---|"
  echo "| $(count caught) | $(count missed) | $(count timeout) | $(count unviable) |"
  if [ "$(count missed)" -gt 0 ]; then
    echo
    echo "No test failed for these changes. Add a test, or delete the code if nobody needs it."
    echo
    sed 's/^/- `/; s/$/`/' "$out/mutants.out/missed.txt"
  fi
} >>"$report"
rm -rf "$out"
case $status in 0 | 2 | 3 | 142) exit 0 ;; *) exit 1 ;; esac
