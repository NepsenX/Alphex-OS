FROM rust:1-trixie AS build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends pkg-config build-essential \
    libgtk-3-dev libwebkit2gtk-4.1-dev libxkbcommon-dev libxcb-render0-dev \
    libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN cargo build --workspace --release

FROM debian:trixie-slim AS runtime
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
    libgtk-3-0 libwebkit2gtk-4.1-0 libxkbcommon0 libxcb1 libgl1 libgl1-mesa-dri \
    xvfb x11vnc novnc websockify x11-utils fonts-dejavu-core openssl \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/alphex-desktop /usr/local/bin/alphex-desktop
COPY --from=build /src/target/release/alphex-server /usr/local/bin/alphex-server
COPY --from=build /src/target/release/bloodd /usr/local/bin/bloodd
COPY --from=build /src/target/release/blood /usr/local/bin/blood
COPY --from=build /src/target/release/alphex-app /usr/local/bin/alphex-app
COPY --from=build /src/target/release/blood-browser /usr/local/bin/blood-browser
COPY config/system-update.blood /etc/alphex/system-update.blood
COPY packaging/docker/novnc-entrypoint.sh /usr/local/bin/alphex-entrypoint
RUN chmod 0755 /usr/local/bin/alphex-entrypoint
LABEL org.opencontainers.image.title="Alphex Linux Desktop Preview"
LABEL org.opencontainers.image.description="Alphex Rust desktop preview and Blood system tools. Container shares host Linux kernel."
LABEL org.opencontainers.image.version="1.1.0"
EXPOSE 6080
ENTRYPOINT ["/usr/local/bin/alphex-entrypoint"]
CMD ["--self-test"]
