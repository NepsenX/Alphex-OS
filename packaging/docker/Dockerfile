FROM debian:trixie-slim

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
       ca-certificates dbus-x11 fonts-dejavu-core openssl \
       libgtk-3-0 libwebkit2gtk-4.1-0 libxkbcommon0 libxkbcommon-x11-0 libxcb1 \
       libgl1 libgl1-mesa-dri \
       xvfb x11vnc novnc websockify x11-utils \
    && rm -rf /var/lib/apt/lists/*

# These are built once on the host by scripts/test-alphex.sh.
# The runtime image deliberately contains no Rust toolchain or Cargo build stage.
COPY target/release/alphex-desktop /usr/local/bin/alphex-desktop
COPY target/release/alphex-server /usr/local/bin/alphex-server
COPY target/release/bloodd /usr/local/bin/bloodd
COPY target/release/blood /usr/local/bin/blood
COPY target/release/alphex-app /usr/local/bin/alphex-app
COPY target/release/blood-browser /usr/local/bin/blood-browser

COPY config/system-update.blood /etc/alphex/system-update.blood
COPY packaging/docker/novnc-entrypoint.sh /usr/local/bin/alphex-entrypoint

RUN chmod 0755 /usr/local/bin/alphex-entrypoint \
    && chmod 0755 /usr/local/bin/alphex-desktop /usr/local/bin/alphex-server \
       /usr/local/bin/bloodd /usr/local/bin/blood /usr/local/bin/alphex-app \
       /usr/local/bin/blood-browser

LABEL org.opencontainers.image.title="Alphex Linux Desktop Preview"
LABEL org.opencontainers.image.description="Prebuilt Alphex Rust desktop and Blood tools on the host Linux kernel."
LABEL org.opencontainers.image.version="1.2.0"

EXPOSE 6080
ENTRYPOINT ["/usr/local/bin/alphex-entrypoint"]
CMD ["--self-test"]
