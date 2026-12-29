FROM debian:bookworm-slim AS build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends build-essential pkg-config libsdl2-dev \
    && rm -rf /var/lib/apt/lists/*
WORKDIR /src
COPY . .
RUN make clean release

FROM debian:bookworm-slim AS runtime
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
    && apt-get install -y --no-install-recommends libsdl2-2.0-0 \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/build/alphex-desktop /usr/local/bin/alphex-desktop
COPY --from=build /src/build/alphex-server /usr/local/bin/alphex-server
LABEL org.opencontainers.image.title="Alphex Desktop OS 1.0 Foundation"
LABEL org.opencontainers.image.description="CPU-only Desktop profile preview; Docker shares the host kernel."
LABEL org.opencontainers.image.version="1.0.0-foundation"
ENTRYPOINT ["/usr/local/bin/alphex-desktop"]
CMD ["--self-test"]
