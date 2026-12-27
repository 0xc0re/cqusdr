#!/usr/bin/env bash
# Builds programs/rade.c, which turns RADE into speech. The Dockerfile runs this.
#
#   tools/rade.sh RADE_SOURCE OPUS_SOURCE TEXT_SOURCE FOLDER
#
# RADE_SOURCE is https://github.com/freedv/rade_c (BSD license), OPUS_SOURCE the
# unpacked opus-1.6.1.tar.gz from https://downloads.xiph.org (BSD license),
# and TEXT_SOURCE https://github.com/freedv/freedv-backend (BSD license), which
# reads the call signs.
# Nothing is downloaded from here, and nothing in the sources is run, only
# compiled. By hand it is only of use to a programs/digital-voice.py that runs without a
# box and has FOLDER in its PATH: those of tools/programs.sh have what is in the image.
set -euo pipefail

rade=$(realpath "${1:?say where the source of rade_c is}")
opus=$(realpath "${2:?say where the source of Opus 1.6.1 is}")
text=$(realpath "${3:?say where the source of freedv-backend is}")/src
folder=${4:?say which folder to put it in}
own=$(realpath "$(dirname "$0")/../programs/rade.c")
mkdir -p "$folder"
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT

cat >"$work/config.h" <<'C'
#define OPUS_BUILD
#define HAVE_STDINT_H 1
#define HAVE_LRINT 1
#define HAVE_LRINTF 1
#define VAR_ARRAYS 1
#define ENABLE_DEEP_PLC 1
C
# RADE's second version has wider layers than Opus's own networks.
mkdir "$work/dnn"
sed 's/^#define MAX_CONV_INPUTS_ALL .*/#define MAX_CONV_INPUTS_ALL 2048/' "$opus/dnn/nnet.c" >"$work/dnn/nnet.c"
grep -q '^#define MAX_CONV_INPUTS_ALL 2048' "$work/dnn/nnet.c" || { echo "this is not Opus 1.6.1" >&2; exit 1; }

sources=("$own" "$work/dnn/nnet.c")
for name in rade_api rade_speech rade_enc rade_dec rade_enc_data rade_dec_data rade_dsp rade_ofdm rade_bpf rade_acq \
    rade_tx rade_rx rade_enc_v2 rade_dec_v2 rade_sync rade_enc_v2_data rade_dec_v2_data rade_sync_data rade_v2_ofdm \
    rade_tx_v2 rade_rx_v2; do
    sources+=("$rade/src/$name.c")
done
for name in burg freq fargan fargan_data lpcnet_enc lpcnet_tables nnet_default parse_lpcnet_weights pitchdnn pitchdnn_data; do
    sources+=("$opus/dnn/$name.c")
done
for name in kiss_fft celt_lpc pitch mathops; do
    sources+=("$opus/celt/$name.c")
done
# Common since 2013. Without it, it is too slow.
arch=; [[ $(uname -m) != x86_64 ]] || arch=-march=x86-64-v3
# Its log would say call signs, so it gets none.
mkdir -p "$work/text/util/logging" "$work/text/pipeline"
printf '#define log_debug(...) ((void)0)\n#define log_info(...) ((void)0)\n#define log_warn(...) ((void)0)\n#define log_error(...) ((void)0)\n' >"$work/text/util/logging/ulog.h"
cp "$text"/util/{audio_spin_mutex,freedv_sanitizers}.h "$work/text/util/"
cp "$text"/pipeline/{rade_text.cpp,rade_text.h,ldpc_*.h,HRA_56_56.h} "$work/text/pipeline/"
g++ -std=c++20 -O3 $arch -w -c "$work/text/pipeline/rade_text.cpp" -o "$work/text.o"
gcc -O3 $arch -ffunction-sections -fdata-sections -DHAVE_CONFIG_H -DIS_BUILDING_RADE_API=1 -w \
    -I"$work" -I"$opus/dnn" -I"$opus/celt" -I"$opus/silk" -I"$opus/include" -I"$opus" -I"$rade/src" -I"$work/text/pipeline" \
    "${sources[@]}" "$work/text.o" -static -Wl,--gc-sections -lstdc++ -lm -o "$folder/rade-speech"
echo rade-speech
