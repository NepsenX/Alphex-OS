# Alphex-OS Remote Desktop (QEMU + noVNC)

Real remote-desktop launcher for booting an **Alphex-OS** ISO/image inside **QEMU** and viewing it from any browser via **noVNC** (replaces the earlier static `index.html` simulator).

## Usage on a Linux Host

```bash
chmod +x remote-desktop/start-qemu-novnc.sh
ISO_PATH=/path/to/alphex-os.iso RAM_MB=512 CPUS=1 ./remote-desktop/start-qemu-novnc.sh
```

Then open `http://<host>:6080/vnc.html` in your browser.

## Docker Build

```bash
docker build -f remote-desktop/Dockerfile -t alphex-os-remote .
docker run -p 6080:6080 -v /path/to/alphex-os.iso:/iso/alphex-os.iso:ro \
  -e ISO_PATH=/iso/alphex-os.iso alphex-os-remote
```
