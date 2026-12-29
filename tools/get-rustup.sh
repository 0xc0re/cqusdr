#!/usr/bin/env bash
# For a check on a machine that may have no Rust. GitHub's own have rustup already.
set -euo pipefail
command -v rustup >/dev/null && exit
curl --proto '=https' --tlsv1.2 --silent --show-error --fail --retry 3 https://sh.rustup.rs | sh -s -- -y --quiet --profile minimal --default-toolchain none
# Found by the steps after this one.
echo "${CARGO_HOME:-$HOME/.cargo}/bin" >>"${GITHUB_PATH:?only for a check on GitHub}"
