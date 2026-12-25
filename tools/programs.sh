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
# The image already on this machine. Never downloaded from here.
image=${2:-slechev/openwebrxplus-softmbe@sha256:5350218b9d943d159236efa8d896f4efe6dcc178c4dcb7063ace9694a4c76892}
programs=(jt9 wsprd dumphfdl dumpvdl2 acarsdec dump1090 dump978 direwolf redsea rtl_433
    msk144decoder rs41mod dfm09mod m10mod m20mod mts01mod lorarx)

[[ -z $radios ]] || programs=(SoapySDRUtil soapy_connector rtl_test rtl_connector rtl_tcp)

# Goes into a script, so nothing but an image's name will do.
[[ $image =~ ^[A-Za-z0-9][A-Za-z0-9._/:@-]*$ ]] || { echo "not the name of an image: $image" >&2; exit 1; }

mkdir -p "$folder"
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
        run="exec timeout -s KILL 115 stdbuf -oL $name \"\$@\""
    else
        # These end with their input. One that doesn't is stopped along with its box,
        # even when the server that started it is gone.
        run="{ cat && sleep 2 && kill -KILL -1; } | stdbuf -oL $name \"\$@\""
    fi
    cat >"$folder/$name" <<EOF
#!/bin/sh
# Made by tools/programs.sh.
exec docker run --rm --init --interactive --pull never --network none --log-driver none --read-only --tmpfs /tmp:size=64m \\
    --cap-drop ALL --security-opt no-new-privileges --memory 512m --pids-limit 64 --cpus 2 \\
    --user \$(id -u):\$(id -g) --volume "\$PWD:\$PWD" --workdir "\$PWD" --env HOME=/tmp --env OMP_NUM_THREADS=1 \\
    --entrypoint /bin/sh $image -c '$run' $name "\$@"
EOF
    chmod +x "$folder/$name"
    echo "$name"
done

[[ -z $radios ]] || exit 0

# Digital voice is our own little program around the image's libraries.
script=$(realpath "$(dirname "$0")/../programs/digital-voice.py")
# Made by tools/rade.sh, if it was.
rade=; [[ -x $folder/rade-speech ]] && rade="--volume \"$(realpath "$folder")/rade-speech:/rade-speech:ro\" "
if docker run --rm --pull never --network none --entrypoint python3 "$image" -c 'import digiham, pycsdr' 2>/dev/null; then
    cat >"$folder/digital-voice" <<EOF
#!/bin/sh
# Made by tools/programs.sh.
exec docker run --rm --init --interactive --pull never --network none --log-driver none --read-only --tmpfs /tmp:size=64m \\
    --cap-drop ALL --security-opt no-new-privileges --memory 512m --pids-limit 64 --cpus 1 \\
    --user \$(id -u):\$(id -g) --volume "$script:/digital-voice.py:ro" $rade--env HOME=/tmp \\
    --entrypoint /bin/sh $image -c '{ cat && sleep 2 && kill -KILL -1; } | python3 -u /digital-voice.py "\$@"' digital-voice "\$@"
EOF
    chmod +x "$folder/digital-voice"
    echo digital-voice
fi

script=$(realpath "$(dirname "$0")/../programs/js8.py")
if docker run --rm --pull never --network none --entrypoint python3 "$image" -c 'import js8py' 2>/dev/null; then
    cat >"$folder/js8-text" <<EOF
#!/bin/sh
# Made by tools/programs.sh.
exec docker run --rm --init --interactive --pull never --network none --log-driver none --read-only --tmpfs /tmp:size=64m \\
    --cap-drop ALL --security-opt no-new-privileges --memory 512m --pids-limit 64 --cpus 2 \\
    --user \$(id -u):\$(id -g) --volume "\$PWD:\$PWD" --workdir "\$PWD" --volume "$script:/js8.py:ro" --env HOME=/tmp \\
    --entrypoint /usr/bin/timeout $image -s KILL 40 python3 /js8.py "\$@"
EOF
    chmod +x "$folder/js8-text"
    echo js8-text
fi
