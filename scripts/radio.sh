#!/usr/bin/env bash
# Runs the SDRplay service and soapy_connector in a disposable container, for
# cqusdr to use through ConnectorSource. Samples are on 127.0.0.1:4590 and
# commands on 127.0.0.1:4591.
#
#   scripts/radio.sh start [center in Hz] [samples per second]
#   scripts/radio.sh restart [center in Hz] [samples per second]
#   scripts/radio.sh run [center in Hz] [samples per second]
#   scripts/radio.sh stop
#   scripts/radio.sh logs
#
# Without numbers it begins at 7150000 Hz with 500000 samples per second.
# CQ_GAIN is passed to the radio as it is: "auto" (the default) or a number.
# CQ_RADIO_PROGRAM is the path of a cqusdr-soapy (programs/radio) to use in place of the
# image's soapy_connector, and CQ_RADIO_IMAGE another image, with sdrplay_apiService in it
# and either of the two programs. Both are for trying them out: without them all is as before.
# Use "restart" when the server reports the radio lost and it doesn't recover:
# SDRplay's service can hang without exiting. "run" is a restart that stays until
# the container ends, and ends it when stopped itself, for tools/services.sh.
set -euo pipefail

# The image already on this machine. Never downloaded from here.
image=${CQ_RADIO_IMAGE:-slechev/openwebrxplus-softmbe@sha256:5350218b9d943d159236efa8d896f4efe6dcc178c4dcb7063ace9694a4c76892}
name='cqusdr-radio'
live='openwebrx'

fail() {
    echo "radio.sh: $*" >&2
    exit 1
}

# There is one radio, and real people may be listening to it. Anything other
# than a clear "not running" stops us, including not being able to ask Docker.
refuse_while_live() {
    local state
    state=$(docker ps --all --filter "name=^/?${live}\$" --format '{{.State}}') ||
        fail "can't ask Docker whether $live is running, so not starting"
    case "$state" in
        '' | exited | created | dead) ;;
        *) fail "$live is $state and using the radio, so not starting" ;;
    esac
}

stop() {
    if [[ -n $(docker ps --all --quiet --filter "name=^/?${name}\$") ]]; then
        docker stop --time 10 "$name" >/dev/null
        # --rm deletes it in the background; wait so the name is free again.
        for _ in {1..50}; do
            [[ -n $(docker ps --all --quiet --filter "name=^/?${name}\$") ]] || return 0
            sleep 0.2
        done
        fail "$name didn't go away"
    fi
}

start() {
    local center=${1:-7150000} rate=${2:-500000} gain=${CQ_GAIN:-auto}
    [[ $center =~ ^[0-9]+$ ]] || fail "the center must be whole hertz, not '$center'"
    [[ $rate =~ ^[0-9]+$ ]] || fail "the rate must be whole samples per second, not '$rate'"
    [[ $gain =~ ^(auto|[0-9]+)$ ]] || fail "CQ_GAIN must be 'auto' or a number, not '$gain'"
    local own=()
    if [[ -n ${CQ_RADIO_PROGRAM:-} ]]; then
        [[ $CQ_RADIO_PROGRAM == /* && -x $CQ_RADIO_PROGRAM && $CQ_RADIO_PROGRAM != *:* ]] ||
            fail "CQ_RADIO_PROGRAM must be the full path of a program, not '$CQ_RADIO_PROGRAM'"
        own=(--volume "$CQ_RADIO_PROGRAM:/usr/local/bin/cqusdr-soapy:ro")
    fi
    refuse_while_live

    # The connector listens on 127.0.0.1 only, so it needs the host's network.
    # 189 is USB; the whole bus is mounted because the radio changes its device
    # number when its firmware loads or it is plugged in again.
    # The image is OpenWebRX's and would look for its web page to tell whether all is well.
    docker run --detach --rm --init --pull never --no-healthcheck \
        --name "$name" \
        --network host \
        --volume /dev/bus/usb:/dev/bus/usb \
        --device-cgroup-rule 'c 189:* rmw' \
        --security-opt no-new-privileges \
        --memory 1g --pids-limit 256 \
        --log-opt max-size=5m \
        "${own[@]}" \
        --entrypoint bash \
        "$image" -c '
            program=soapy_connector radio=
            # Ours lets go of the radio when told to, for which the service still has to be there.
            trap "if [ \$program = cqusdr-soapy ] && [ -n \"\$radio\" ]; then kill \$radio; wait \$radio; fi
                kill \$(jobs -p) 2>/dev/null; exit 0" TERM INT
            ! command -v cqusdr-soapy >/dev/null || program=cqusdr-soapy
            while true; do
                # What a killed service leaves here keeps the next from starting.
                rm -rf /dev/shm/*
                sdrplay_apiService &
                sleep 2
                $program --device driver=sdrplay --port 4590 --control 4591 \
                    --antenna "Antenna A" --settings rfnotch_ctrl=true,dabnotch_ctrl=true \
                    --frequency "$1" --samplerate "$2" --gain "$3" &
                radio=$!
                wait -n
                echo "the radio program or its service ended, starting both again" >&2
                kill $(jobs -p) 2>/dev/null
                wait
                sleep 3
            done
        ' radio "$center" "$rate" "$gain" >/dev/null
    echo "Started $name. See 'scripts/radio.sh logs'."
}

command=${1:-}
[[ $# -eq 0 ]] || shift
case "$command" in
    start) start "$@" ;;
    restart)
        refuse_while_live
        stop
        start "$@"
        ;;
    run)
        refuse_while_live
        stop
        trap 'stop; exit 0' TERM INT
        start "$@"
        docker wait "$name" >/dev/null &
        wait $! || true
        fail "$name ended"
        ;;
    stop) stop ;;
    logs) docker logs --follow --tail 100 "$name" ;;
    *) fail "use: start, restart, run, stop or logs" ;;
esac
