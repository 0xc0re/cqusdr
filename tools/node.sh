#!/usr/bin/env bash
# Runs Node for the checks of the types, from the top of the repository, or says what is missing. Building and running
# cqusdr needs no Node.
#
#   tools/node.sh SCRIPT [ARGUMENT ...]
set -euo pipefail
cd "$(dirname "$0")/.."
least=$(sed -n 's/.*"node": ">=\([0-9]*\)".*/\1/p' package.json)
node= found=
# The one in PATH, or the newest that nvm has, which only interactive shells have in theirs.
for one in "$(type -P node || true)" $(ls -d "${NVM_DIR:-$HOME/.nvm}"/versions/node/v*/bin/node 2>/dev/null | sort -rV); do
    [[ -x $one ]] || continue
    version=$("$one" --version 2>/dev/null) || continue
    major=${version#v} major=${major%%.*}
    [[ $major =~ ^[0-9]+$ ]] || continue
    [[ $major -lt $least ]] || { node=$one; break; }
    found+=" $version at $one."
done
[[ -n $node ]] || {
    echo "FAIL Checking the types of the page needs Node $least or newer, and none was found in PATH or by nvm.$found Get it from https://nodejs.org, or with: nvm install $least" >&2
    exit 1
}
wanted=$(sed -n 's/.*"typescript": "\(.*\)".*/\1/p' package.json)
there=$(sed -n 's/^ *"version": "\(.*\)".*/\1/p' node_modules/typescript/package.json 2>/dev/null || true)
[[ $there == "$wanted" ]] || {
    on_path=; [[ $node == "$(type -P node || true)" ]] || on_path="PATH=$(dirname "$node"):\$PATH "
    echo "FAIL Checking the types of the page needs TypeScript $wanted in $PWD/node_modules, and there is ${there:-none}. Get it there with: ${on_path}npm ci --ignore-scripts" >&2
    exit 1
}
exec "$node" --disable-warning=ExperimentalWarning "$@"
