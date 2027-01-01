# The program that drives a radio through SoapySDR, in an image of its own: our cqusdr-soapy
# with the drivers of Airspy, HackRF and others, or with SDRplay's. Used by compose.soapy.yml and compose.sdrplay.yml.
#
#   docker build --target soapy --tag cqusdr-radio programs/radio       Airspy, HackRF, LimeSDR and others
#   tools/sdrplay.sh                                                    shows SDRplay's license and asks
#
# SDRplay's software is fetched from SDRplay, on the computer of whoever accepted its license.
# An image with it in is for that computer: don't pass it on.

ARG BASE=debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979

FROM $BASE AS build
RUN apt-get update && apt-get install --yes --no-install-recommends ca-certificates cmake curl g++ gcc libsoapysdr-dev make \
    && rm -rf /var/lib/apt/lists/*

FROM build AS program
COPY cqusdr-soapy.c /src/
RUN gcc -std=c11 -O2 -Wall -Wextra -o /cqusdr-soapy /src/cqusdr-soapy.c -lSoapySDR -lm -lpthread

# Two drivers that Debian 13 doesn't have, 0.2.1 under the MIT license and 0.2.4 under the LGPL 2.1.
FROM build AS drivers
RUN apt-get update && apt-get install --yes --no-install-recommends libad9361-dev libairspyhf-dev libiio-dev libusb-1.0-0-dev pkg-config \
    && rm -rf /var/lib/apt/lists/*
ADD https://github.com/pothosware/SoapyAirspyHF.git#0b3daf0b47c3c1d0857c873bb184f6a86a37333c /src/airspyhf
ADD https://github.com/pothosware/SoapyPlutoSDR.git#0046115838a3c024e5f5869701c45a8d85060d6e /src/plutosdr
RUN for one in airspyhf plutosdr; do cmake -S /src/$one -B /b/$one -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr \
        -DCMAKE_POLICY_VERSION_MINIMUM=3.5 && cmake --build /b/$one --parallel 2 && DESTDIR=/out cmake --install /b/$one || exit 1; done \
    && mkdir -p /out/usr/share/doc/soapy-drivers && for one in airspyhf plutosdr; do cp /src/$one/LICENSE* /out/usr/share/doc/soapy-drivers/$one || exit 1; done

FROM $BASE AS soapy
# More of Debian's drivers: --build-arg DRIVERS="... soapysdr0.8-module-uhd"
ARG DRIVERS="soapysdr0.8-module-airspy soapysdr0.8-module-bladerf soapysdr0.8-module-hackrf soapysdr0.8-module-lms7 soapysdr0.8-module-rtlsdr"
RUN apt-get update && apt-get install --yes --no-install-recommends libad9361-0 libairspyhf1 libiio0 libsoapysdr0.8 $DRIVERS \
    && rm -rf /var/lib/apt/lists/*
COPY --from=drivers /out /
COPY --from=program /cqusdr-soapy /usr/local/bin/
ENTRYPOINT ["cqusdr-soapy"]

# --- SDRplay ---

FROM build AS sdrplay-license
ARG SDRPLAY_VERSION=3.15.2
ARG SDRPLAY_FROM=https://www.sdrplay.com/software
# The SHA-256 of SDRplay_RSP_API-Linux-VERSION.run. SDRplay publishes none, so somebody has to
# decide which to trust. Without one nothing is fetched.
ARG SDRPLAY_SHA256=
RUN set -eu; stop() { echo "$*" >&2; exit 1; }; name="SDRplay_RSP_API-Linux-$SDRPLAY_VERSION.run"; \
    echo "$SDRPLAY_SHA256" | grep -qxE '[0-9a-f]{64}' \
        || stop "No checksum is set for SDRplay's installer, so it is not fetched. docs/install.md says under With an SDRplay what to do."; \
    curl --fail --silent --show-error --location --max-filesize 50000000 --output "/$name" "$SDRPLAY_FROM/$name" \
        || stop "$SDRPLAY_FROM/$name can't be fetched."; \
    echo "$SDRPLAY_SHA256  /$name" | sha256sum --check --status \
        || stop "What came from SDRplay is not the file this recipe knows. It has the SHA-256 $(sha256sum "/$name" | cut -d ' ' -f 1). Nothing of it was run."; \
    mkdir /sdrplay; cd /sdrplay; sh "/$name" --tar xf || stop "$name can't be unpacked."; rm "/$name"; \
    [ -s sdrplay_license.txt ] || stop "There is no license in $name where it is expected, so nobody could accept it."
CMD ["cat", "/sdrplay/sdrplay_license.txt"]

FROM sdrplay-license AS sdrplay-accepted
# "accepted:" and the SHA-256 of the license. tools/sdrplay.sh writes it after a person has typed it out in words.
ARG SDRPLAY_LICENSE=
ARG TARGETARCH
RUN if [ "$SDRPLAY_LICENSE" != "accepted:$(sha256sum sdrplay/sdrplay_license.txt | cut -d ' ' -f 1)" ]; then \
        echo "Nobody here has accepted SDRplay's license, or it is another one now. Run tools/sdrplay.sh, which shows it and asks." >&2; exit 1; fi \
    && cd /sdrplay && from=${TARGETARCH:-$(dpkg --print-architecture)} \
    && install -D -t /out/usr/local/lib "$from"/libsdrplay_api.so.*.* && install -D -t /out/usr/local/bin "$from/sdrplay_apiService" \
    && install -D -m 644 -t /out/usr/local/include inc/*.h && install -D -m 644 -t /out/usr/share/doc/sdrplay sdrplay_license.txt \
    && ldconfig -n /out/usr/local/lib && ln -s "$(basename /out/usr/local/lib/libsdrplay_api.so.*.*)" /out/usr/local/lib/libsdrplay_api.so

FROM build AS sdrplay-driver
COPY --from=sdrplay-accepted /out /
# SoapySDRPlay3 0.5.3, under the MIT license.
ADD https://github.com/pothosware/SoapySDRPlay3.git#6cc31316b730503cee3e30906ff1975175a16400 /src
RUN ldconfig && cmake -S /src -B /b -DCMAKE_BUILD_TYPE=Release -DCMAKE_INSTALL_PREFIX=/usr && cmake --build /b --parallel 2 \
    && DESTDIR=/out cmake --install /b && install -D -m 644 /src/LICENSE.txt /out/usr/share/doc/soapysdrplay3/LICENSE.txt

FROM $BASE AS sdrplay
RUN apt-get update && apt-get install --yes --no-install-recommends libsoapysdr0.8 libudev1 libusb-1.0-0 && rm -rf /var/lib/apt/lists/*
COPY --from=sdrplay-accepted /out /
COPY --from=sdrplay-driver /out /
COPY --from=program /cqusdr-soapy /usr/local/bin/
COPY --chmod=755 with-sdrplay.sh /usr/local/bin/
RUN ldconfig
ENTRYPOINT ["with-sdrplay.sh"]
