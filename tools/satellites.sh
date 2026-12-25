#!/usr/bin/env bash
# Builds the image that reads weather satellites, then makes it usable by the
# server: a closed box like those of tools/programs.sh, with more memory.
# Downloads SatDump and parts of Ubuntu, about 250 MB, all of fixed versions.
#
#   tools/satellites.sh FOLDER
#
# Put FOLDER in the server's PATH.
set -euo pipefail

folder=${1:?say which folder to put it in}
image=cqusdr-satellites:1.2.2
docker build --tag "$image" "$(dirname "$0")/../programs/satellites"

mkdir -p "$folder"
cat >"$folder/satellite-pictures" <<EOF
#!/bin/sh
# Made by tools/satellites.sh.
exec docker run --rm --init --interactive --pull never --network none --log-driver none --read-only --tmpfs /tmp:size=256m \\
    --cap-drop ALL --security-opt no-new-privileges --memory 1g --memory-swap 1g --pids-limit 256 --cpus 2 \\
    --user \$(id -u):\$(id -g) --env HOME=/tmp \\
    --entrypoint /usr/bin/python3 $image -Iu /pictures.py "\$@"
EOF
chmod +x "$folder/satellite-pictures"
echo satellite-pictures
