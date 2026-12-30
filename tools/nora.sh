#!/usr/bin/env bash
# Builds programs/nora.c, which turns NORA V2 into speech. The Dockerfile runs this.
#
#   tools/nora.sh NORA_SOURCE FOLDER
#
# NORA_SOURCE is https://github.com/ibelinp/nora-vocoder (MIT license). The program
# goes to FOLDER/bin, and the weights of its network with the license to FOLDER/lib.
# Nothing is downloaded from here, and nothing in the sources is run, only compiled.
set -euo pipefail

nora=$(realpath "${1:?say where the source of nora-vocoder is}")/v2
folder=${2:?say which folder to put it in}
own=$(realpath "$(dirname "$0")/../programs/nora.c")
mkdir -p "$folder/bin" "$folder/lib"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# Common since 2013. Without it, it is several times slower.
arch=; [[ $(uname -m) != x86_64 ]] || arch=-march=x86-64-v3
# Its author wants fast-math. Our own part looks for what is no number, so it goes without.
gcc -std=c99 -O3 $arch -ffast-math -w -c "$nora/c/nora2.c" -o "$work/nora2.o"
gcc -std=c11 -O3 $arch -Wall -Wextra -I"$nora/c" "$own" "$work/nora2.o" -static -lm -o "$folder/bin/nora-speech"
install -m 644 "$nora/weights/nora2.bin" "$folder/lib/nora2.bin"
install -m 644 "$nora/../LICENSE" "$folder/lib/nora2.LICENSE"
echo nora-speech
