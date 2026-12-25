#!/usr/bin/env bash
# Commits only what passes everything, and then runs a command, such as one that
# restarts a server with the new version.
#
#   tools/ship.sh MESSAGE_FILE [COMMAND ...]
#
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || . ~/.cargo/env
message=$(realpath "${1:?say which file holds the commit message}"); shift
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

cargo fmt --check
tools/licenses.py --check
(tools/capped.sh cargo clippy --workspace --all-targets -- -D warnings && tools/capped.sh cargo test --workspace) >"$work/rust" 2>&1 & rust=$!
tools/page-check.sh >"$work/page" 2>&1 & page=$!
good=1
for part in rust page; do
    if wait "${!part}"; then echo "ok   $part"
    # Some browser checks measure time, which a compiler beside them disturbs.
    elif [[ $part == page ]] && { grep -E "^FAIL" "$work/page"; tools/page-check.sh >"$work/page" 2>&1; }; then
        echo "ok   page, the second time, without the compiler running"
    else
        good=0
        echo "FAIL $part"
        grep -E "^error|FAIL|panicked|Error" -A4 "$work/$part" | head -40
    fi
done
[[ $good == 1 ]] || { echo "nothing was committed"; exit 1; }
tools/capped.sh cargo build --release 2>&1 | tail -1
git add -A
git commit --quiet --file "$message"
git log -1 --format='committed %h %s'
[[ $# == 0 ]] || "$@"
