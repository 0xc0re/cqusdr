#!/usr/bin/env bash
# Runs whisper.cpp's server for captions, on this machine only: the container answers on
# one port of 127.0.0.1, and its network has no way out to the internet.
#
#   scripts/speech.sh start | stop
#   scripts/speech.sh run       starts it afresh and stays until it ends, for tools/services.sh
#
# With CQ_SPEECH_CPU set it stays off the graphics card.
# CQ_SPEECH_MODELS is the folder with the model, CQ_SPEECH_MODEL its file name.
set -euo pipefail
cd "$(dirname "$0")/.."
fail() { echo "speech.sh: $*" >&2; exit 1; }
here() { docker image inspect "$1" >/dev/null 2>&1; }

# The versions this was tried with. Never downloaded from here.
from=ghcr.io/ggml-org/whisper.cpp
cpu=$from@sha256:c45c0fc61b198c0e9d360ddeffa3c6964c6713dce55ea79bdf07e29f148a9e7e
card=$from@sha256:49cca87204813de4fca8476163c1bbe60ee04a7cda0ef6b33c6ae73841e4c40f

# choose PINNED TAG: the image to use. Another version under the usual tag will do, but says so.
choose() {
    if here "$1"; then image=$1
    elif here "$2"; then
        image=$2
        echo "speech.sh: using $2 as it is here. The version this was tried with: docker pull $1" >&2
    else return 1; fi
}
# With a graphics card that Docker may use, captions run there and leave the processor alone.
options=() program=/app/build/bin/whisper-server
if [[ -z ${CQ_SPEECH_CPU:-} ]] && nvidia-smi >/dev/null 2>&1 && choose "$card" "$from:main-vulkan"; then
    program=whisper-server options=(--device nvidia.com/gpu=all)
else
    choose "$cpu" "$from:main" || image=
fi
name='cqusdr-speech'
models=$(realpath "${CQ_SPEECH_MODELS:-data/models}")
model=${CQ_SPEECH_MODEL:-ggml-small.en-q5_1.bin}

# A network of its own that hides nobody behind this computer's address, so nothing
# finds its way back from outside. Names are not looked up either. This computer itself
# can still be reached from it.
network() {
    local hides='com.docker.network.bridge.enable_ip_masquerade'
    docker network inspect "$name" >/dev/null 2>&1 || docker network create --opt "$hides=false" "$name" >/dev/null
    [[ $(docker network inspect "$name" --format "{{index .Options \"$hides\"}}") == false ]] ||
        fail "the Docker network $name has a way out; remove it with: docker network rm $name"
}

start() {
    [[ -n $image ]] || fail "Docker doesn't answer or has no image for this: docker pull $cpu"
    [[ -f $models/$model ]] || fail "no $models/$model"
    network
    docker run --detach --rm --init --pull never --name "$name" --network "$name" --dns 127.0.0.1 \
        --memory 3g --cpus 4 --security-opt no-new-privileges --cap-drop ALL --log-opt max-size=5m \
        --publish 127.0.0.1:8178:8178 --volume "$models:/models:ro" \
        "${options[@]}" --entrypoint "$program" "$image" \
        -m "/models/$model" --host 0.0.0.0 --port 8178 -t 4 -l en -sns -nf >/dev/null
    echo "Started $name on 127.0.0.1:8178."
}

case "${1:-}" in
    start) start ;;
    run)
        docker stop --time 5 "$name" >/dev/null 2>&1 || true
        # --rm deletes it in the background; the name has to be free again.
        for _ in {1..50}; do docker container inspect "$name" >/dev/null 2>&1 || break; sleep 0.2; done
        trap 'docker stop --time 5 "$name" >/dev/null 2>&1; exit 0' TERM INT
        start
        docker wait "$name" >/dev/null &
        wait $! || true
        echo "speech.sh: $name ended" >&2
        exit 1
        ;;
    stop) docker stop "$name" >/dev/null ;;
    *) echo "speech.sh: use start, run or stop" >&2; exit 1 ;;
esac
