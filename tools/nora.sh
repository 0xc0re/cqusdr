#!/usr/bin/env bash
# Builds programs/nora.c, which turns NORA V2, NORA V1 and Mondrian into speech, once for
# each. The Dockerfile runs this.
#
#   tools/nora.sh NORA_SOURCE MONDRIAN_SOURCE FOLDER
#
# The sources are https://github.com/ibelinp/nora-vocoder and
# https://github.com/ibelinp/mondrian-vocoder (both MIT license). The programs go to
# FOLDER/bin, and the weights of their networks with the licenses to FOLDER/lib.
# Nothing is downloaded from here, and nothing in the sources is run, only compiled.
set -euo pipefail

nora=$(realpath "${1:?say where the source of nora-vocoder is}")
mondrian=$(realpath "${2:?say where the source of mondrian-vocoder is}")
folder=${3:?say which folder to put it in}
own=$(realpath "$(dirname "$0")/../programs/nora.c")
mkdir -p "$folder/bin" "$folder/lib"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

# Common since 2013. Without it, it is several times slower.
arch=; [[ $(uname -m) != x86_64 ]] || arch=-march=x86-64-v3
#   one NAME SOURCE LIBRARY WEIGHTS OPTION
one() {
    # Its author wants fast-math. Our own part looks for what is no number, so it goes without.
    gcc -std=c99 -O3 $arch -ffast-math -w -c "$2/c/$3.c" -o "$work/$1.o"
    gcc -std=c11 -O3 $arch -Wall -Wextra "$5" -I"$2/c" "$own" "$work/$1.o" -static -lm -o "$folder/bin/$1-speech"
    install -m 644 "$2/weights/$4" "$folder/lib/$1.bin"
}
one nora "$nora/v2" nora2 nora2.bin -DNORA2
one nora1 "$nora" nora nora.bin -DNORA1
one mondrian "$mondrian" mondrian mondrian.bin -DMONDRIAN
install -m 644 "$nora/LICENSE" "$folder/lib/nora.LICENSE"
install -m 644 "$mondrian/LICENSE" "$folder/lib/mondrian.LICENSE"
echo nora-speech nora1-speech mondrian-speech
