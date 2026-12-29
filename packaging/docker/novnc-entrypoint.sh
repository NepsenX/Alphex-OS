#!/bin/sh
set -eu

if [ "$#" -eq 0 ] || [ "$1" != "--novnc" ]; then
    exec /usr/local/bin/alphex-desktop "$@"
fi

if [ -z "$VNC_PASSWORD" ]; then
    echo "VNC_PASSWORD is required for --novnc mode." >&2
    exit 2
fi

# Classic RFB VNC authentication uses exactly eight password bytes.
LC_ALL=C
export LC_ALL
case "$VNC_PASSWORD" in
    ????????) ;;
    *)
        echo "VNC_PASSWORD must be exactly 8 ASCII characters." >&2
        exit 2
        ;;
esac

SCREEN="1280x720x24"
export DISPLAY=:0
PASS_FILE="/tmp/alphex-vnc.pass"
APP_PID=""
WEBSOCKIFY_PID=""
X11VNC_PID=""
XVFB_PID=""

Xvfb "$DISPLAY" -screen 0 "$SCREEN" -nolisten tcp -noreset &
XVFB_PID=$!

cleanup() {
    status=$?
    trap - EXIT INT TERM
    for pid in "$APP_PID" "$WEBSOCKIFY_PID" "$X11VNC_PID" "$XVFB_PID"; do
        if [ -n "$pid" ]; then
            kill "$pid" 2>/dev/null || true
        fi
    done
    wait 2>/dev/null || true
    rm -f "$PASS_FILE"
    exit "$status"
}
trap cleanup EXIT INT TERM

attempt=0
until xdpyinfo -display "$DISPLAY" >/dev/null 2>&1; do
    attempt=$((attempt + 1))
    if [ "$attempt" -ge 50 ]; then
        echo "Xvfb did not become ready." >&2
        exit 1
    fi
    sleep 0.1
done

x11vnc -storepasswd "$VNC_PASSWORD" "$PASS_FILE" >/dev/null
chmod 600 "$PASS_FILE"

# VNC listens only on container loopback. Browser traffic enters via websockify.
x11vnc -display "$DISPLAY" -rfbport 5900 -localhost -forever \
    -shared -rfbauth "$PASS_FILE" -noxdamage -quiet &
X11VNC_PID=$!

websockify --web=/usr/share/novnc/ 6080 127.0.0.1:5900 &
WEBSOCKIFY_PID=$!

/usr/local/bin/alphex-desktop --window &
APP_PID=$!

wait "$APP_PID"
