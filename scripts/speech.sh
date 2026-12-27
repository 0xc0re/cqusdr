#!/usr/bin/env bash
# Runs whisper.cpp's server for captions, on this machine only: the container
# gets no way out to the internet other than the port it answers on.
#
#   scripts/speech.sh start | stop
#   scripts/speech.sh run       starts it afresh and stays until it ends, for tools/services.sh
#
# With CQ_SPEECH_CPU set it stays off the graphics card.
# CQ_SPEECH_MODELS is the folder with the model, CQ_SPEECH_MODEL its file name.
set -euo pipefail
cd "$(dirname "$0")/.."
# With a graphics card that Docker may use, captions run there and leave the processor alone.
image='ghcr.io/ggml-org/whisper.cpp:main' program=/app/build/bin/whisper-server card=()
if [[ -z ${CQ_SPEECH_CPU:-} ]] && nvidia-smi >/dev/null 2>&1 && docker image inspect ghcr.io/ggml-org/whisper.cpp:main-vulkan >/dev/null 2>&1; then
    image='ghcr.io/ggml-org/whisper.cpp:main-vulkan' program=whisper-server card=(--device nvidia.com/gpu=all)
fi
name='cqusdr-speech'
models=$(realpath "${CQ_SPEECH_MODELS:-data/models}")
model=${CQ_SPEECH_MODEL:-ggml-small.en-q5_1.bin}

start() {
    [[ -f $models/$model ]] || { echo "speech.sh: no $models/$model" >&2; exit 1; }
    docker run --detach --rm --init --pull never --name "$name" \
        --memory 3g --cpus 4 --security-opt no-new-privileges --cap-drop ALL --log-opt max-size=5m \
        --publish 127.0.0.1:8178:8178 --volume "$models:/models:ro" \
        "${card[@]}" --entrypoint "$program" "$image" \
        -m "/models/$model" --host 0.0.0.0 --port 8178 -t 4 -l en -sns -nf >/dev/null
    echo "Started $name on 127.0.0.1:8178."
}

case "${1:-}" in
    start) start ;;
    run)
        docker stop --time 5 "$name" >/dev/null 2>&1 || true
        # --rm deletes it in the background; the name has to be free again.
        for _ in {1..50}; do docker inspect "$name" >/dev/null 2>&1 || break; sleep 0.2; done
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
