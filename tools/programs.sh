#!/usr/bin/env bash
# Makes the decoder programs inside a Docker image usable by the server, each in
# a closed box: no network, no files but its own folder, little memory.
#
#   tools/programs.sh FOLDER [IMAGE]
#   tools/programs.sh --radios FOLDER [IMAGE]
#
# The second makes the programs that find and drive radios instead. Their boxes
# see the USB devices and, to pass samples on, this computer's network. SDRplay's
# service runs in the box beside them, so no other one may run on this computer.
#
# Put FOLDER in the server's PATH. Without Docker, install the programs
# themselves instead; the server only looks for their names.
set -euo pipefail

radios=
[[ ${1:-} != --radios ]] || { radios=yes; shift; }
folder=${1:?say which folder to put them in}
# Our own, made by `docker build --target decoders --tag cqusdr-decoders .`
# Never downloaded from here.
image=${2:-cqusdr-decoders}
docker image inspect "$image" >/dev/null 2>&1 || { echo "there is no image $image here; docs/decoders.md says how to make it" >&2; exit 1; }
programs=(jt9 wsprd dumphfdl dumpvdl2 dump978 rtl_433
    msk144decoder rs41mod dfm09mod m10mod m20mod mts01mod lorarx)

[[ -z $radios ]] || programs=(cqusdr-soapy SoapySDRUtil soapy_connector rtl_test rtl_connector rtl_tcp)

# No file larger than the server lets a program write in all (ROOM in host/program.rs).
# It sees to the rest, but a box can go on for a while after the server gave up on it.
largest=67108864

# Goes into a script, so nothing but an image's name will do.
[[ $image =~ ^[A-Za-z0-9][A-Za-z0-9._/:@-]*$ ]] || { echo "not the name of an image: $image" >&2; exit 1; }

mkdir -p "$folder"

# For programs that start anew every few seconds: they share one box that is kept
# ready, since making a box takes longer than many of them run. It is as closed as
# the others, sees only the folder that holds the server's working folders, and ends
# by itself once nothing has used it for ten minutes.
#   ready NAME COMMAND [MORE OPTIONS FOR THE BOX]
ready() {
    cat >"$folder/$1" <<EOF
#!/bin/sh
# Made by tools/programs.sh.
above=\${PWD%/*}
box=cqusdr-ready-\$(printf '%s' "$1 $image \$(id -u) \$above" | cksum | cut -d ' ' -f 1)
work() {
    docker exec --user "\$(id -u):\$(id -g)" --workdir "\$PWD" --env HOME="\$PWD" --env TMPDIR="\$PWD" --env OMP_NUM_THREADS=1 \\
        "\$box" /bin/sh -c ': >.started; touch /box/used; $2' $1 "\$@"
}
is_ready() { [ "\$(docker container inspect --format '{{.State.Running}}' "\$box" 2>/dev/null)" = true ]; }
make() {
    # Where the server works straight in /tmp, the box has that one already.
    tmp='--tmpfs /tmp:size=64m'; [ "\$above" != /tmp ] || tmp=
    docker run --detach --rm --init --no-healthcheck --name "\$box" --pull never --network none --log-driver none --read-only --tmpfs /box:size=1m,mode=1777 \$tmp \\
        --cap-drop ALL --security-opt no-new-privileges --memory 2g --pids-limit 256 --cpus 4 --ulimit fsize=$largest \\
        --user "\$(id -u):\$(id -g)" --volume "\$above:\$above" ${3:-}--entrypoint /bin/sh \\
        $image -c 'touch /box/used; while sleep 60 && [ -n "\$(find /box/used -mmin -10)" ]; do :; done' >/dev/null 2>&1
    for patience in 1 2 3 4 5 6 7 8 9 10; do is_ready && break; sleep 0.2; done
}
# A program that began says itself how it went. One that never did is tried again,
# after making the box if there is none. Of several that make it at once, one succeeds.
for try in 1 2 3; do
    rm -f .started
    work "\$@" 2>/dev/null
    result=\$?
    [ \$result -ne 0 ] && [ ! -e .started ] || exit \$result
    is_ready || make
done
exit \$result
EOF
    chmod +x "$folder/$1"
    echo "$1"
}
found=$(docker run --rm --pull never --network none --entrypoint /bin/sh "$image" -c \
    'for p in "$@"; do command -v "$p" >/dev/null && echo "$p"; done' - "${programs[@]}") || true
for name in "${programs[@]}"; do
    grep -qxF -- "$name" <<<"$found" || continue
    if [[ -n $radios ]]; then
        # The box ends as soon as its input, the program or SDRplay's service does.
        run="case \"\$*\" in *driver=sdrplay*) sdrplay_apiService >/dev/null 2>&1 & sleep 2 ;; esac"
        case $name in
            SoapySDRUtil | rtl_test) run="$run; exec timeout -s KILL 11 $name \"\$@\"" network=none ;;
            *) run="$run; exec 3<&0; cat <&3 >/dev/null & stdbuf -oL $name \"\$@\" & wait -n; exit 1" network=host ;;
        esac
        cat >"$folder/$name" <<EOF
#!/bin/sh
# Made by tools/programs.sh --radios.
exec docker run --rm --init --interactive --pull never --network $network \\
    --volume /dev/bus/usb:/dev/bus/usb --device-cgroup-rule 'c 189:* rmw' \\
    --security-opt no-new-privileges --memory 1g --pids-limit 128 --log-driver none \\
    --entrypoint /bin/bash $image -c '$run' $name "\$@"
EOF
        chmod +x "$folder/$name"
        echo "$name"
        continue
    fi
    if [[ $name == jt9 || $name == wsprd ]]; then
        # These work through one file and end. The server stops them sooner if it has to.
        ready "$name" "exec timeout -s KILL 115 stdbuf -oL $name \"\$@\""
        continue
    fi
    # These end with their input. One that doesn't is stopped along with its box,
    # even when the server that started it is gone.
    run="{ cat && sleep 2 && kill -KILL -1; } | stdbuf -oL $name \"\$@\""
    cat >"$folder/$name" <<EOF
#!/bin/sh
# Made by tools/programs.sh.
exec docker run --rm --init --interactive --pull never --network none --log-driver none --read-only --tmpfs /tmp:size=64m \\
    --cap-drop ALL --security-opt no-new-privileges --memory 512m --pids-limit 64 --cpus 2 --ulimit fsize=$largest \\
    --user \$(id -u):\$(id -g) --volume "\$PWD:\$PWD" --workdir "\$PWD" --env HOME=/tmp --env OMP_NUM_THREADS=1 \\
    --entrypoint /bin/sh $image -c '$run' $name "\$@"
EOF
    chmod +x "$folder/$name"
    echo "$name"
done

[[ -z $radios ]] || exit 0

# Digital voice is our own little program around the image's libraries.
# Its boxes read a copy, so that work on it here never reaches a server that runs.
#   copy NAME
copy() {
    mkdir -p "$folder/scripts"
    install -m 644 "$(dirname "$0")/../programs/$1" "$folder/scripts/$1.new"
    mv "$folder/scripts/$1.new" "$folder/scripts/$1"
    script=$(realpath "$folder/scripts/$1")
}
copy digital-voice.py
if docker run --rm --pull never --network none --entrypoint python3 "$image" -c 'import digiham, pycsdr' 2>/dev/null; then
    cat >"$folder/digital-voice" <<EOF
#!/bin/sh
# Made by tools/programs.sh.
exec docker run --rm --init --interactive --pull never --network none --log-driver none --read-only --tmpfs /tmp:size=64m \\
    --cap-drop ALL --security-opt no-new-privileges --memory 512m --pids-limit 64 --cpus 1 --ulimit fsize=$largest \\
    --user \$(id -u):\$(id -g) --volume "$script:/digital-voice.py:ro" --env HOME=/tmp \\
    --entrypoint /bin/sh $image -c '{ cat && sleep 2 && kill -KILL -1; } | python3 -u /digital-voice.py "\$@"' digital-voice "\$@"
EOF
    chmod +x "$folder/digital-voice"
    echo digital-voice
fi

copy js8.py
if docker run --rm --pull never --network none --entrypoint python3 "$image" -c 'import js8py' 2>/dev/null; then
    ready js8-text 'exec timeout -s KILL 40 python3 /js8.py "$@"' "--volume \"$script:/js8.py:ro\" "
fi
