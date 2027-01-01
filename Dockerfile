# cqusdr with the programs that read what is on the air. Each is built from its source
# at the commit named here; the rest is Debian's. docs/decoders.md says whose they are,
# under which license, and what is left out: SDRplay's driver, which may not be passed
# on, for one. The first time takes 10 to 30 minutes.
#
#   docker build --tag cqusdr .                                      the station with all of them
#   docker build --build-arg DECODERS=few --tag cqusdr .             with the three Debian has, in a few minutes
#   docker build --build-arg CQ_BUILD=$(git rev-parse --short HEAD) ...   says its commit in --version and the overview
#   tools/image.sh build VERSION                                     the one that is published, which is the second
#   docker build --target decoders --tag cqusdr-decoders .           only the programs, for tools/programs.sh
#
# DMR, D-Star, Fusion, NXDN and P25 need a voice codec that patents may cover where
# you are. It is only built when you ask: --build-arg VOICE_CODEC=yes
ARG DECODERS=decoders

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS build
RUN apt-get update && apt-get install --yes --no-install-recommends \
        autoconf automake build-essential ca-certificates cmake file gfortran git libao-dev libasound2-dev libboost-all-dev \
        libcjson-dev libcodec2-dev libconfig++-dev libcurl4-openssl-dev libfaad-dev libfec-dev libfftw3-dev libglib2.0-dev libicu-dev \
        libjansson-dev libliquid-dev libogg-dev libopus-dev libpcap-dev libprotobuf-dev \
        libpulse-dev librtlsdr-dev libsamplerate0-dev libsndfile1-dev libsoapysdr-dev libspeexdsp-dev libtool libudev-dev libusb-1.0-0-dev \
        libxml2-dev meson nlohmann-json3-dev pkg-config protobuf-compiler python3-dev python3-setuptools \
        qt5-qmake qtbase5-dev zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*
ENV MAKEFLAGS=-j4 CMAKE_BUILD_PARALLEL_LEVEL=4 CMAKE_INSTALL_PREFIX=/usr/local CMAKE_POLICY_VERSION_MINIMUM=3.5
WORKDIR /src

# --- Aircraft ---

FROM build AS libacars
ADD https://github.com/szpajder/libacars.git#88402846bd0521627503e13c7c69e513f37979a0 .
RUN cmake -B b -DCMAKE_BUILD_TYPE=Release && cmake --build b && DESTDIR=/out cmake --install b

FROM build AS dumphfdl
COPY --from=libacars /out /
ADD https://github.com/szpajder/dumphfdl.git#bb7234bdf12ff1ca5f1dc99a5710555f968c4e6e .
RUN ldconfig && cmake -B b -DCMAKE_BUILD_TYPE=Release -DSOAPYSDR=OFF && cmake --build b && DESTDIR=/out cmake --install b

FROM build AS dumpvdl2
COPY --from=libacars /out /
ADD https://github.com/szpajder/dumpvdl2.git#686e87f2294ef6275855ba7364bd4bb9a0f8f56a .
RUN ldconfig && cmake -B b -DCMAKE_BUILD_TYPE=Release -DRTLSDR=OFF -DMIRISDR=OFF -DSDRPLAY=OFF -DSDRPLAY3=OFF -DSOAPYSDR=OFF \
    && cmake --build b && DESTDIR=/out cmake --install b

FROM build AS dump978
ADD https://github.com/flightaware/dump978.git#f40aa9a0d2d0a0067c0c628b44ba316f7049b8ce .
RUN make dump978-fa VERSION=11.1 && install -D dump978-fa /out/usr/local/bin/dump978

# --- Sensors, balloons, LoRa, meteor scatter ---

FROM build AS rtl_433
ADD https://github.com/merbanan/rtl_433.git#ea7d504877df751a202432d47dbb0c425ab0a93c .
RUN cmake -B b -DCMAKE_BUILD_TYPE=Release -DENABLE_RTLSDR=OFF -DENABLE_SOAPYSDR=OFF -DENABLE_OPENSSL=OFF \
    && cmake --build b && install -D b/src/rtl_433 /out/usr/local/bin/rtl_433

FROM build AS sondes
ADD https://github.com/rs1729/RS.git#a69621005be4ffc174ca7ae172c9183661097f2a .
RUN cd demod/mod && make rs41mod dfm09mod m10mod mXXmod mts01mod && mv mXXmod m20mod \
    && install -D -t /out/usr/local/bin rs41mod dfm09mod m10mod m20mod mts01mod

# Part of dxlAPRS by OE5DXL, under the GPL. The repository of dxlAPRS has only an older one.
FROM build AS lorarx
ADD https://github.com/prabathbr/RTLSDR-MeshCore-LoRa-decoder.git#075ed16d2b31e2df82e5e4838d7ed638429f6382 .
RUN cd src/lorarx-src && gcc -O3 -w -I. -DSOCKET=int -o /tmp/lorarx lorarx.c loraprotocols.c aprspos.c aprsstr.c osi.c osic.c Select.c soundctl.c tcp.c udp.c -lm \
    && install -D /tmp/lorarx /out/usr/local/bin/lorarx

FROM build AS msk144decoder
ADD https://github.com/alexander-sholohov/msk144decoder.git#761d0b3a61cde664d4c25b1c6ff1d9c0e395af23 .
# One at a time: its two programs write the same files on the way.
RUN cmake -B b -DCMAKE_BUILD_TYPE=Release && cmake --build b --parallel 1 && DESTDIR=/out cmake --install b

# --- Digital voice ---

FROM build AS csdr
ADD https://github.com/luarvique/csdr.git#2684a5cc3301edb17d5f0f38fc0be52653494167 csdr
ADD https://github.com/luarvique/pycsdr.git#8a0b78c67309bbeb9319ea2dc3f7726df052be78 pycsdr
RUN cmake -S csdr -B b -DCMAKE_BUILD_TYPE=Release && cmake --build b && DESTDIR=/out cmake --install b && cp -a /out/. / && ldconfig \
    && cd pycsdr && python3 setup.py install --root /out --install-layout=deb

FROM csdr AS dab
ADD https://github.com/jketterl/csdr-eti.git#0aba1a333e3e1212523e0378c07b0cd7344e2623 eti
ADD https://github.com/jketterl/pycsdr-eti.git#676663b4d796fbadd18dfcae0c3b80eb1b1f9147 pyeti
RUN cp -a /out/. / && rm -rf /out && sed -i 's/Csdr::csdr/csdr++/' eti/src/CMakeLists.txt && cmake -S eti -B e -DCMAKE_BUILD_TYPE=Release && cmake --build e && DESTDIR=/out cmake --install e \
    && cp -a /out/. / && ldconfig && cd pyeti && python3 setup.py install --root /out --install-layout=deb

FROM csdr AS digiham
ARG VOICE_CODEC=no
ADD https://github.com/jketterl/codecserver.git#8caf36aab936c5587fa404572b2c59c6ab7d4339 codecserver
ADD https://github.com/luarvique/digiham.git#beec78229edb8e049f8b82729498def952b79cc1 digiham
ADD https://github.com/luarvique/pydigiham.git#9ab0f239130d3f0aea5ac15d4b209ed7db2b88be pydigiham
ADD https://github.com/arancormonk/mbelib-neo.git#dc9fd9e61333979bdfba34f7570e64f504b83bfc mbelib
ADD https://github.com/knatterfunker/codecserver-softmbe.git#66397fcff051a91371673dcdc82b50bd05ac9c53 softmbe
# The driver was written for the codec's forerunner, which sounds worse.
RUN sed -i 's/&errs, &errs2, err_str, /\&result, /; s/&prev_mp_enhanced, 3)/\&prev_mp_enhanced)/; s/char err_str\[64\];/mbe_process_result result; mbe_initProcessResult(\&result);/; s/<mbelib.h>/<mbelib-neo\/mbelib.h>/' softmbe/src/softmbesession.?pp \
    && sed -i 's/codecserver mbe)/codecserver mbe-neo)/' softmbe/src/CMakeLists.txt \
    && cp -a /out/. / && rm -rf /out && ldconfig \
    && one() { cmake -S $1 -B b-$1 -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_LIBDIR=lib -DCMAKE_CXX_FLAGS=-I/usr/local/include/codecserver -DMBELIB_BUILD_TESTS=OFF -DMBELIB_BUILD_EXAMPLES=OFF && cmake --build b-$1 && DESTDIR=/out cmake --install b-$1 && cp -a /out/. / && ldconfig; } \
    && one codecserver && one digiham && { [ "$VOICE_CODEC" != yes ] || { one mbelib && one softmbe; }; } \
    && cd pydigiham && python3 setup.py install --root /out --install-layout=deb

FROM build AS m17
ADD https://github.com/mobilinkd/m17-cxx-demod.git#9b8cec24d3f8d5e9f7f6e9c23661439e32343d6b .
RUN cmake -B b -DCMAKE_BUILD_TYPE=Release -DCMAKE_CXX_FLAGS=-I/src/blaze && cmake --build b --target m17-demod \
    && install -D b/apps/m17-demod /out/usr/local/bin/m17-demod

# Later versions no longer have it.
FROM build AS freedv
ADD https://github.com/drowe67/codec2.git#06d4c11e699b0351765f10398abb4f663a984f36 .
RUN cmake -B b -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DUNITTEST=OFF && cmake --build b --target freedv_rx \
    && install -D "$(find b -name freedv_rx -type f)" /out/usr/local/bin/freedv_rx

FROM build AS rade
ADD https://github.com/freedv/rade_c.git#9d7a950dd6139d3a054a57a98aa19fae52471f6c rade
ADD https://github.com/freedv/freedv-backend.git#43761e38920012c790c4941e39e1b0b2a2cefd59 text
ADD --checksum=sha256:6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1 https://downloads.xiph.org/releases/opus/opus-1.6.1.tar.gz opus.tar.gz
COPY tools/rade.sh tools/
COPY programs/rade.c programs/
RUN tar -xzf opus.tar.gz && tools/rade.sh rade opus-1.6.1 text /out/usr/local/bin

FROM build AS nora
ADD https://github.com/ibelinp/nora-vocoder.git#7b4b3d1b586c09af5b8a7cbb3471dc47038e32d9 nora
ADD https://github.com/ibelinp/mondrian-vocoder.git#e99a1733c37514b0490075fb9c2635296c80bce5 mondrian
COPY tools/nora.sh tools/
COPY programs/nora.c programs/
RUN tools/nora.sh nora mondrian /out/usr/local

# --- Broadcasts ---

FROM build AS nrsc5
ADD https://github.com/theori-io/nrsc5.git#5c0de4d593defb94d03896fa4798b8ab20bf448b .
RUN cmake -B b -DCMAKE_BUILD_TYPE=Release && cmake --build b && DESTDIR=/out cmake --install b

# With Debian's free sound library, not the usual one, whose terms don't go with the GPL.
# So it can't play the newest kind of sound, xHE-AAC.
FROM build AS dream
ADD https://github.com/rafael2k/dream.git#6a1380ac94eaae68fbb40db5e3c2d8f8eca116a6 .
RUN sed -i -E '/^ +(CONFIG|PKGCONFIG) \+= fdk-aac$/d' dream.pro \
    && /usr/lib/qt5/bin/qmake CONFIG+=console DEFINES+=USE_CONSOLEIO && make && install -D dream /out/usr/local/bin/dream

# --- Together ---

FROM build AS js8py
ADD https://github.com/jketterl/js8py.git#f7e394b7892d26cbdcce5d43c0b4081a2a6a48f6 .
RUN python3 setup.py install --root /out --install-layout=deb

# Three programs of two big ones with windows, which would bring hundreds of others along.
FROM build AS wsjtx
RUN apt-get update && cd /tmp && apt-get download wsjtx js8call && for one in *.deb; do dpkg -x $one x; done \
    && install -D -t /out/usr/local/bin x/usr/bin/jt9 x/usr/bin/wsprd x/usr/bin/js8

FROM build AS all
COPY --from=libacars /out /all
COPY --from=dumphfdl /out /all
COPY --from=dumpvdl2 /out /all
COPY --from=dump978 /out /all
COPY --from=rtl_433 /out /all
COPY --from=sondes /out /all
COPY --from=lorarx /out /all
COPY --from=msk144decoder /out /all
COPY --from=csdr /out /all
COPY --from=dab /out /all
COPY --from=digiham /out /all
COPY --from=m17 /out /all
COPY --from=freedv /out /all
COPY --from=rade /out /all
COPY --from=nora /out /all
COPY --from=nrsc5 /out /all
COPY --from=dream /out /all
COPY --from=js8py /out /all
COPY --from=wsjtx /out /all
RUN cd /all/usr && rm -rf include local/include local/share local/lib/cmake local/lib/pkgconfig share lib/systemd \
    && find . -name '*.a' -delete && find . -type f \( -name '*.so*' -o -perm -100 \) -exec strip --strip-unneeded {} + 2>/dev/null || true
# What of Debian's they need, found by looking rather than by a list that grows old.
RUN cp -a /all/. / && ldconfig && find /all -type f \( -name '*.so*' -o -path '*/bin/*' \) -exec ldd {} + 2>/dev/null \
        | awk '/=> \/(usr\/)?lib/ { print $3 }' | sort -u | xargs -r realpath | sort -u \
        | while read -r file; do dpkg -S "$file" "/${file#/usr/}" 2>/dev/null || true; done \
        | cut -d: -f1 | sort -u >/needs \
    && ! find /all -type f \( -name '*.so*' -o -path '*/bin/*' \) -exec ldd {} + 2>/dev/null | grep 'not found'

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS decoders
COPY --from=all /needs /tmp/needs
RUN apt-get update && apt-get install --yes --no-install-recommends ca-certificates dablin python3 python3-pkg-resources $(cat /tmp/needs) \
    && rm -rf /var/lib/apt/lists/* /tmp/needs
COPY --from=all /all /
COPY docs/decoders.md /usr/share/doc/cqusdr/
RUN ldconfig

# --- The station ---

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS few-wsjtx
# Two of its programs (FT8 and its relatives), what they need, and whose they are. The windows
# of the rest would bring 120 packages along. Packages that only a file is from are named in
# taken-from, so that tools/image.sh finds their source too.
RUN apt-get update && apt-get install --yes --no-install-recommends wsjtx \
    && install -D -t /out/usr/bin /usr/bin/jt9 /usr/bin/wsprd && install -D -m 644 -t /out/usr/share/doc/wsjtx /usr/share/doc/wsjtx/copyright \
    && mkdir -p /out/usr/share/doc/cqusdr && dpkg-query -W -f '${source:Package} ${source:Version}\n' wsjtx >/out/usr/share/doc/cqusdr/taken-from \
    && ldd /out/usr/bin/* | awk '/=> \/(usr\/)?lib/ { print $3 }' | sort -u | xargs realpath | sort -u \
        | while read -r file; do dpkg -S "$file" "/${file#/usr/}" 2>/dev/null || true; done | cut -d: -f1 | sort -u >/needs && test -s /needs

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS few
COPY --from=few-wsjtx /needs /tmp/needs
RUN apt-get update && apt-get install --yes --no-install-recommends ca-certificates rtl-433 $(cat /tmp/needs) \
    && rm -rf /var/lib/apt/lists/* /tmp/needs
COPY --from=few-wsjtx /out /

FROM rust:1-trixie@sha256:6b610a3d7898d4531aee71ec90b7ac072f128c323e5719af8ff8a97fd1fbe663 AS server
WORKDIR /src
COPY . .
# The commit it is built from, which it can't find out here: .git isn't copied.
ARG CQ_BUILD=
# What Cargo fetched and built stays on this computer for the next time, not in the image.
# Cargo goes by the age of files, so ours are made new, or another copy of this repository
# would get the program of the one before.
# Without the debug information the program is a fifth as large, and a crash still names its functions.
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/src/target,sharing=locked \
    find crates web programs -type f -exec touch {} + \
    && cargo build --release --locked --package cq-server && strip --strip-debug -o /cqusdr target/release/cqusdr

FROM $DECODERS AS station
# rtl-sdr has rtl_tcp. The two programs are ours, around the libraries of others.
RUN apt-get update && apt-get install --yes --no-install-recommends rtl-sdr && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --create-home cqusdr \
    && install --directory --owner cqusdr /data
COPY --from=server /cqusdr /usr/local/bin/cqusdr
COPY programs/digital-voice.py programs/js8.py /tmp/
RUN if command -v python3 >/dev/null; then \
        install /tmp/digital-voice.py /usr/local/bin/digital-voice && install /tmp/js8.py /usr/local/bin/js8-text; fi; rm /tmp/*.py
COPY LICENSE THIRD-PARTY.txt /usr/share/doc/cqusdr/
USER cqusdr
# Whether it is the published one. The page then says how to get the programs it lacks.
ARG READY_MADE=
ENV CQ_READY_MADE=$READY_MADE
# As in tools/cqusdr.service.
ENV MALLOC_ARENA_MAX=8
VOLUME /data
EXPOSE 8095
# Whether the server answers, not whether a radio works: 503 says that none does, and starting
# the server again would not plug one in.
HEALTHCHECK --start-period=30s CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8095 && printf 'GET /healthz HTTP/1.0\\r\\n\\r\\n' >&3 && head -1 <&3 | grep -qE '^HTTP/1.[01] (200|503) '"]
ENTRYPOINT ["cqusdr", "--listen", "0.0.0.0:8095", "--data", "/data"]
