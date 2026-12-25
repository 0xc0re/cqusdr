#!/bin/sh
# Run a command in its own scope with a hard memory limit, so that a runaway
# test can only kill itself and not the terminal or the machine.
# Usage: tools/capped.sh cargo test        (CQ_MEMORY=12G for the big checks)
#
# Only two cargo commands run at a time on this machine, however many people
# or agents ask; the others wait their turn. Locks end with their process.
if [ "$1" = cargo ]; then
  turns=${XDG_RUNTIME_DIR:-/tmp}
  exec 8>"$turns/cqusdr-turn-1" 9>"$turns/cqusdr-turn-2"
  until flock -n 8 || flock -n 9; do sleep 1; done
fi
exec systemd-run --user --scope --quiet --collect \
  -p MemoryMax="${CQ_MEMORY:-6G}" -p MemorySwapMax=0 -p OOMPolicy=kill "$@"
