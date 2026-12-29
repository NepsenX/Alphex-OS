FROM debian:bookworm-slim AS build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential pkg-config libsdl2-dev libsdl2-ttf-dev fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN make clean release
FROM debian:bookworm-slim AS runtime
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends \
       libsdl2-2.0-0 libsdl2-ttf-2.0-0 fonts-dejavu-core xvfb x11vnc novnc websockify x11-utils \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/build/alphex-desktop /usr/local/bin/alphex-desktop
COPY --from=build /src/build/alphex-server /usr/local/bin/alphex-server
COPY packaging/docker/novnc-entrypoint.sh /usr/local/bin/alphex-entrypoint
RUN chmod 0755 /usr/local/bin/alphex-entrypoint
LABEL org.opencontainers.image.title="Alphex Desktop OS 1.0 Foundation"
LABEL org.opencontainers.image.description="2D desktop-shell user-space preview with SDL2 CPU rendering and optional noVNC display. Docker shares the host kernel."
LABEL org.opencontainers.image.version="1.0.0-foundation"
EXPOSE 6080
ENTRYPOINT ["/usr/local/bin/alphex-entrypoint"]
CMD ["--self-test"]
