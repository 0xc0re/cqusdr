# SatDump, a GPL program, with the few lines that hand its pictures on.
# Built only by tools/satellites.sh, when the owner wants it.
FROM ubuntu:24.04@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09
ADD --checksum=sha256:68672f0d1bb76d5646d02ad2cbbeaa7549bed5ecedf4ee27d0d8467e72cf3221 \
    https://github.com/SatDump/SatDump/releases/download/1.2.2/satdump_1.2.2_ubuntu_24.04_amd64.deb /tmp/satdump.deb
# Everything else as Ubuntu had it on this day.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates \
    && apt-get update --snapshot 20261224T000000Z \
    && apt-get install --yes --no-install-recommends --snapshot 20261224T000000Z \
        /tmp/satdump.deb ocl-icd-libopencl1 python3-minimal python3-numpy python3-pil \
    && rm -rf /tmp/satdump.deb /var/lib/apt/lists/*
# Its diary would fill the little room it gets.
RUN sed -i '/"log_to_file"/,/"value"/s/true/false/' /usr/share/satdump/satdump_cfg.json
COPY pictures.py /pictures.py
