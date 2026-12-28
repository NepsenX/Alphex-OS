# Minimal Alpine-based Alphex-OS remote desktop container (QEMU + noVNC)
FROM alpine:3.20

RUN apk add --no-cache \
    bash \
    qemu-system-x86_64 \
    xvfb \
    x11vnc \
    novnc \
    websockify \
    gcc \
    musl-dev \
    python3

WORKDIR /opt/alphex-os
COPY engine/ ./engine/
COPY kernel/ ./kernel/
COPY remote-desktop/start-qemu-novnc.sh ./start-qemu-novnc.sh
RUN chmod +x ./start-qemu-novnc.sh \
    && gcc -O3 engine/alphex_stream.c -o /usr/local/bin/alphex_stream \
    && gcc -O3 engine/alphex_ml_governor.c -lm -o /usr/local/bin/alphex_ml_governor

EXPOSE 6080
CMD ["./start-qemu-novnc.sh"]
