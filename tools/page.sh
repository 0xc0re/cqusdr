#!/usr/bin/env bash
# Says the folder with the files of the page as the server has them, for the page checks: web/, with JavaScript in
# place of TypeScript. It builds only when something in web/ changed, and never changes a folder it has named. What
# nobody asked for within a day goes away.
#
#   tools/page.sh
#
# If the build fails it says why, by file and line, and ends with 1.
set -euo pipefail
cd "$(dirname "$0")/.."
target=${CARGO_TARGET_DIR:-target}; [[ $target == /* ]] || target=$PWD/$target
all=$target/page
sources() { find web crates/web -maxdepth 1 -type f ! -name '.*' -print0; find crates/web/src -type f -print0; printf 'Cargo.lock\0'; }
state() { sources | sort -z | xargs -0 sha256sum | sha256sum | cut -c1-16; }
now=$(state) folder=$all/$now
if [[ ! -d $folder ]]; then
    mkdir -p "$all"
    exec 9>"$all/.turn"; flock 9
    command -v cargo >/dev/null || [[ ! -e ~/.cargo/env ]] || . ~/.cargo/env
    command -v cargo >/dev/null || { echo "FAIL The page is made by the Rust build, and there is no cargo. Get Rust from https://rustup.rs, or name a folder that tools/page.sh made in CQ_PAGE" >&2; exit 1; }
    # Cargo takes turns on a machine where several work; one that only checks this has nobody to wait for.
    cargo=(tools/capped.sh cargo); [[ -z ${CI-} ]] && command -v systemd-run >/dev/null || cargo=(cargo)
    work=$(mktemp -d "$all/.new-XXXXXX"); trap 'rm -rf "$work"' EXIT
    # What changes while it is built counts for the next folder, so it is built until nothing did.
    while now=$(state) folder=$all/$now; [[ ! -d $folder ]]; do
        # Release, because the first time takes 20 seconds that way and two minutes the other.
        "${cargo[@]}" build --quiet --release --locked --package cq-web --bin page 9>&- 2>"$work/said" || {
            sed -nE 's/^error: (cq-web@[^ ]*: )?(web\/.*)/\2/p' "$work/said" >"$work/places"
            if [[ -s $work/places ]]; then cat "$work/places"; else cat "$work/said"; fi >&2
            echo "FAIL the page couldn't be built" >&2; exit 1
        }
        rm -rf "$work/files"
        "$target/release/page" "$work/files"
        [[ $(state) != "$now" ]] || mv -T "$work/files" "$folder"
    done
fi
touch "$folder"
find "$all" -mindepth 1 -maxdepth 1 -type d -mmin +1440 -exec rm -rf {} + 2>/dev/null || true
echo "$folder"
