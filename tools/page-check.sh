#!/usr/bin/env bash
# The browser checks, with a headless Chrome of their own.
#
#   tools/page-check.sh [--only check|check_more|check_line|check_sound|check_pocket|check_glide|check_morning|check_settings|check_room] [--shots FOLDER] [--themes FOLDER] [--logs FOLDER]
#   tools/page-check.sh --image      which image it needs, for docker pull
#
# --only pictures --shots docs/pictures takes the pictures of the README again.
# One run at a time on this machine, since they share ports; others wait.
set -euo pipefail
cd "$(dirname "$0")/.."
parts=(check check_more check_line check_sound check_pocket check_glide check_morning check_settings check_room)
options=()
# Chrome 160.0.8195.45. Pinned, so that a newer one can't change what passes; this is the only place.
image=chromedp/headless-shell@sha256:4e0b5aa7371da0f37d5aec4287254ee074753ad220a25206332a11459ae2e0b0
logs=
while [[ $# -gt 0 ]]; do
    case $1 in
        --image) echo "$image"; exit ;;
        --only) parts=("${2:?which one}"); shift 2 ;;
        --logs) logs=${2:?which folder}; mkdir -p "$logs"; shift 2 ;;
        *) options+=("$1"); shift ;;
    esac
done
docker image inspect "$image" >/dev/null 2>&1 || {
    echo "FAIL the page check needs an image that is not here (or Docker does not run). Get it with: docker pull $image" >&2
    exit 1
}
exec 7>"${XDG_RUNTIME_DIR:-/tmp}/cqusdr-page-check"
flock 7
# Themes are private to a station, so they are only in the main checkout, if anywhere.
themes=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null || echo ./x)")/data/try/themes
[[ " ${options[*]-} " == *" --themes "* || ! -d $themes ]] || options+=(--themes "$themes")
work=$(mktemp -d); trap 'docker rm -f cq-page-check >/dev/null 2>&1; rm -rf "$work"' EXIT
# PAGE_CPUS=1.5 shows what a slow machine makes of it, together with CQ_SLOW=1.
docker run -d --pull never --rm --init --name cq-page-check ${PAGE_CPUS:+--cpus "$PAGE_CPUS"} --network host --entrypoint /headless-shell/headless-shell "$image" \
    --no-sandbox --remote-debugging-address=127.0.0.1 --remote-debugging-port=9334 --remote-allow-origins='*' \
    --autoplay-policy=no-user-gesture-required --enable-unsafe-swiftshader >/dev/null
for patience in {1..100}; do curl --silent --output /dev/null http://127.0.0.1:9334/json/version && break; sleep 0.1; done
running=()
for part in "${parts[@]}"; do
    python3 "web/tests/$part.py" ${options[@]+"${options[@]}"} >"$work/$part" 2>&1 & running+=($!)
done
good=0
for n in "${!parts[@]}"; do
    wait "${running[n]}" || { good=1; echo "${parts[n]}:"; grep -E "^FAIL|Error" -A3 "$work/${parts[n]}" | head -40 || tail -5 "$work/${parts[n]}"; }
    # One part by itself is being looked at closely.
    [[ ${#parts[@]} -gt 1 ]] || cat "$work/${parts[n]}"
done
[[ -z $logs ]] || cp "$work"/* "$logs"
[[ $good == 0 ]] && echo "the page passes"
exit $good
