#!/usr/bin/env bash
set -euo pipefail

# Launches an Alphex-OS ISO/image in QEMU with VNC + noVNC web access.
# Usage:
#   ISO_PATH=/path/to/alphex-os.iso ./start-qemu-novnc.sh

ISO_PATH="${ISO_PATH:-}"
RAM_MB="${RAM_MB:-512}"
CPUS="${CPUS:-1}"
VNC_DISPLAY="${VNC_DISPLAY:-:1}"
VNC_PORT="${VNC_PORT:-5901}"
WEB_PORT="${WEB_PORT:-6080}"

echo "=== Alphex-OS Remote Desktop Launcher (QEMU + noVNC) ==="
echo "RAM: ${RAM_MB} MB | CPUs: ${CPUS} | Web port: ${WEB_PORT}"

if [[ -z "${ISO_PATH}" || ! -f "${ISO_PATH}" ]]; then
  echo "Error: Set ISO_PATH to a valid bootable Alphex-OS ISO file." >&2
  echo "Example: ISO_PATH=./alphex-os.iso $0" >&2
  exit 1
fi

echo "Starting websockify/noVNC on http://0.0.0.0:${WEB_PORT} ..."
websockify --web=/usr/share/novnc "${WEB_PORT}" "127.0.0.1:${VNC_PORT}" &
WS_PID=$!
trap 'kill "${WS_PID}" 2>/dev/null || true' EXIT

echo "Starting QEMU..."
exec qemu-system-x86_64 \
  -m "${RAM_MB}" \
  -smp "${CPUS}" \
  -cdrom "${ISO_PATH}" \
  -boot d \
  -vnc "127.0.0.1:${VNC_DISPLAY#:}" \
  -netdev user,id=n1 \
  -device virtio-net-pci,netdev=n1
