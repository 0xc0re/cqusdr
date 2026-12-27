#!/bin/sh
# Proves the whole program on the private recordings; see docs/development.md.
#   tools/accept.sh [net weather captions ft8 time slow load browser]     all by default
# The captions check needs scripts/speech.sh running.
# Needs docker with the images named in tools/accept.py. Downloads nothing.
set -eu
cd "$(dirname "$0")/.."
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
export CQ_RECORDINGS="${CQ_RECORDINGS:-$PWD/recordings}"
tools/capped.sh cargo build --release --quiet -p cq-server --bins --examples
exec python3 tools/accept.py "$@"
