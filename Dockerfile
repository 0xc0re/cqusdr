# cqusdr with the decoder programs Debian has. It holds no SDRplay driver, which
# may not be passed on, and nothing of OpenWebRX. See docs/install.md.
FROM rust:1-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked --package cq-server

FROM debian:trixie-slim
# wsjtx has jt9 and wsprd (FT8 and its relatives), rtl-sdr has rtl_tcp.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates direwolf rtl-433 rtl-sdr wsjtx \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --uid 1000 --create-home cqusdr \
    && install --directory --owner cqusdr /data
COPY --from=build /src/target/release/cqusdr /usr/local/bin/cqusdr
COPY LICENSE THIRD-PARTY.txt /usr/share/doc/cqusdr/
USER cqusdr
VOLUME /data
EXPOSE 8095
HEALTHCHECK --start-period=30s CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8095 && printf 'GET /healthz HTTP/1.0\\r\\n\\r\\n' >&3 && head -1 <&3 | grep -q 200"]
ENTRYPOINT ["cqusdr", "--listen", "0.0.0.0:8095", "--data", "/data"]
