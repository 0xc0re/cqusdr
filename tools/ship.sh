#!/usr/bin/env bash
# Commits only what passes everything, and then runs a command, such as one that
# restarts a server with the new version.
#
#   tools/ship.sh MESSAGE_FILE [COMMAND ...]
#
# It commits all changes to files that git knows. A new file has to be added with
# `git add` first; any other that isn't ignored stops it, since it may be there by
# mistake. So does a file that changes while the checks run.
#
# With recordings and samples in the main checkout, the tests use them.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo >/dev/null || . ~/.cargo/env
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
cat "${1:?say which file holds the commit message}" >"$work/message"; shift

refuse() { echo "$1" >&2; echo "nothing was committed" >&2; exit 1; }

no_strays() {
    local strays
    strays=$(git -c core.quotePath=off ls-files --others --exclude-standard)
    [[ -z $strays ]] || refuse "git doesn't know these files. Add them with git add, or move them away:
$strays"
}

# What would be committed now, as the name of a tree. Leaves what is staged alone.
tree() {
    cp "$(git rev-parse --git-path index)" "$work/index" &&
        GIT_INDEX_FILE=$work/index git add --update &&
        GIT_INDEX_FILE=$work/index git write-tree
}

no_strays
head=$(git rev-parse HEAD)
checked=$(tree)
[[ $checked != "$(git rev-parse 'HEAD^{tree}')" ]] || refuse "there is nothing to commit"

rust() {
    # Both are private and only in the main checkout, if anywhere.
    local main
    main=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir)")
    [[ -n ${CQ_RECORDINGS-} || ! -d $main/recordings ]] || export CQ_RECORDINGS=$main/recordings
    [[ -n ${CQ_SAMPLES-} || ! -d $main/data/samples ]] || export CQ_SAMPLES=$main/data/samples
    tools/capped.sh cargo clippy --workspace --all-targets -- -D warnings >"$work/build" 2>&1 &&
        tools/capped.sh cargo test --workspace --no-run >"$work/build" 2>&1 &&
        CQ_SEEN=$work/seen-server tools/capped.sh cargo test --workspace -- --show-output >"$work/tests" 2>&1
}

# The names of tests that left out something, all of it or a part.
skipped() {
    awk '/^---- .* stdout ----$/ { name = $2 } /^skipped[: ]/ && name != "" { print name }' "$work/tests" | sort -u
}

# First, as it is quick and says what to install if there is no Node.
tools/types.sh --check || refuse "the types of the page don't pass"
tools/types-test.py 2>"$work/types" || { tail -40 "$work/types" >&2; refuse "the checks of the types fail their own tests"; }
cargo fmt --check
tools/licenses.py --check
tools/private-words-test.py
tools/release-test.py
tools/docs-check-test.py
tools/docs-check.py
page() { CQ_SEEN=$work/seen-page tools/page-check.sh >"$work/page" 2>&1; }
good=1
# One after the other: both measure time, and side by side they made each other fail.
for part in rust page; do
    if $part; then echo "ok   $part"
    elif [[ $part == page ]] && { grep -E "^FAIL" "$work/page"; page; }; then
        echo "ok   page, the second time"
    else
        good=0
        echo "FAIL $part"
        if [[ $part == page ]]; then
            grep -E "FAIL|Error" -A4 "$work/page" | head -40 || true
        elif [[ -e $work/tests ]]; then
            # What a test says may come from a private recording, so only its name and place are told.
            grep -E "^test .* FAILED$|^error: test failed" "$work/tests" | head -40 || true
            grep -oE "panicked at [^ ]+\.rs:[0-9]+" "$work/tests" | sort -u | head -40 || true
        else
            grep -E "^error" -A4 "$work/build" | head -40 || true
        fi
    fi
done
if [[ -e $work/tests ]]; then
    skipped >"$work/skipped"
    echo "     $(wc -l <"$work/skipped") tests skipped, wholly or in part$(sed '1s/^/: /; 2,$s/^/, /' "$work/skipped" | tr -d '\n')"
fi
[[ $good == 1 ]] || refuse "not everything passes"
# What was said in those tests, so none has to run again. All of it is made up.
held() { tools/types-seen.py "$work/seen-$1" >"$work/held" 2>&1 || { head -40 "$work/held" >&2; refuse "$2"; }; echo "ok   types of the $1"; }
held server "what the server says in its tests is not what web/protocol-types.ts says"
held page "web/tests/standin.py, or the page beside it, says something else than web/protocol-types.ts"
tools/capped.sh cargo build --release 2>&1 | tail -1
# One at a time on this machine, since its server always has the same port. It measures
# time as well, so it gets a second try.
attack() { flock "${XDG_RUNTIME_DIR:-/tmp}/cqusdr-attack" tools/capped.sh python3 tools/attack.py >"$work/attack" 2>&1; }
if attack; then echo "ok   attack"
elif grep -E "^FAIL" "$work/attack"; attack; then echo "ok   attack, the second time"
else
    echo "FAIL attack"
    grep -E "^FAIL|Error" "$work/attack" || tail -5 "$work/attack"
    refuse "not everything passes"
fi

no_strays
now=$(tree)
[[ $now == "$checked" ]] || refuse "these files changed while the checks ran:
$(git -c core.quotePath=off diff --name-only "$checked" "$now")"
[[ $(git rev-parse HEAD) == "$head" ]] || refuse "someone else committed while the checks ran"
git add --update
[[ $(git write-tree) == "$checked" ]] || refuse "a file changed at the last moment"
git commit --quiet --file "$work/message"
# For tools/release.sh, which releases nothing else. The same for all worktrees.
echo "$checked" >>"$(git rev-parse --path-format=absolute --git-common-dir)/cqusdr-passed"
git log -1 --format='committed %h %s'
[[ $# == 0 ]] || "$@"
