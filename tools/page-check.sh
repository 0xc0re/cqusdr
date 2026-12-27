#!/usr/bin/env bash
# The browser checks, with a headless Chrome of their own.
#
#   tools/page-check.sh [--only check|check_more|check_line|check_sound|check_pocket|check_glide|check_morning|check_settings|check_room] [--shots FOLDER] [--themes FOLDER] [--logs FOLDER]
#
# One run at a time on this machine, since they share ports; others wait.
set -euo pipefail
cd "$(dirname "$0")/.."
parts=(check check_more check_line check_sound check_pocket check_glide check_morning check_settings check_room)
options=()
logs=
while [[ $# -gt 0 ]]; do
    case $1 in
        --only) parts=("${2:?which one}"); shift 2 ;;
        --logs) logs=${2:?which folder}; mkdir -p "$logs"; shift 2 ;;
        *) options+=("$1"); shift ;;
    esac
done
exec 7>"${XDG_RUNTIME_DIR:-/tmp}/cqusdr-page-check"
flock 7
# Themes are private to a station, so they are only in the main checkout, if anywhere.
themes=$(dirname "$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null || echo ./x)")/data/try/themes
[[ " ${options[*]-} " == *" --themes "* || ! -d $themes ]] || options+=(--themes "$themes")
work=$(mktemp -d); trap 'docker rm -f cq-page-check >/dev/null 2>&1; rm -rf "$work"' EXIT
# PAGE_CPUS=1.5 shows what a slow machine makes of it, together with CQ_SLOW=1.
docker run -d --rm --init --name cq-page-check ${PAGE_CPUS:+--cpus "$PAGE_CPUS"} --network host --entrypoint /headless-shell/headless-shell chromedp/headless-shell \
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
