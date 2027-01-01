#!/usr/bin/env bash
# Checks the types of the page: the modules in web/*.ts, with TypeScript, and how often they get around the checks.
#
#   tools/types.sh                 check, and write tools/casts.txt anew when there are fewer casts or new files, and
#                                  web/types/elements.d.ts when web/index.html has other elements
#   tools/types.sh --check         the same, but fail if one of the two would change
#   tools/types.sh --list [FILE]   every cast of all files or of one, by file and line
#
# A module of the page that is JavaScript is refused, and so are `any`, @ts-ignore and @ts-nocheck. So is an `any` that
# nobody wrote, such as what the browser's own words give: it is named where it is read. Casts are `as` (but not `as const`), `!` and @ts-expect-error: they
# are counted for each file in tools/casts.txt. A file that is new there brings its own, and the sum of the others may
# only go down. It needs Node; tools/node.sh says what to do if it is missing.
set -euo pipefail
cd "$(dirname "$0")/.."
case ${1-} in
    --list) shift; exec tools/node.sh tools/types.js list "$@" ;;
    "" | --check) [[ $# -le 1 ]] || { echo "tools/types.sh [--check | --list [FILE]]" >&2; exit 1; } ;;
    *) echo "tools/types.sh [--check | --list [FILE]]" >&2; exit 1 ;;
esac
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
tools/node.sh -e ""
good=1 most=40
tools/page-ids.py "$@" || good=0
for project in . web/types; do
    tools/node.sh node_modules/typescript/bin/tsc --project "$project" --pretty false >"$work/said" 2>&1 && continue
    good=0
    # web/a.ts(3,14): error TS2322: ... becomes web/a.ts:3:14: ..., without the lines that explain it further.
    sed -nE 's/^([^ (][^(]*)\(([0-9]+),([0-9]+)\): error /\1:\2:\3: /p; s/^error /&/p' "$work/said" >"$work/errors"
    [[ -s $work/errors ]] || cp "$work/said" "$work/errors"
    head -n "$most" "$work/errors"
    count=$(wc -l <"$work/errors")
    [[ $count -le $most ]] || echo "and $((count - most)) more"
done
tools/node.sh tools/types.js count "$@" || good=0
[[ $good == 1 ]] || { echo "FAIL the types of the page"; exit 1; }
