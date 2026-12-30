#!/usr/bin/env bash
# Tests current Alphex user-space prototypes; this does not boot the independent kernel.
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
INSTALL_DEPS=0
RUN_DOCKER=0

usage() {
  cat <<'USAGE'
Usage: bash scripts/test-alphex.sh [--install-deps] [--docker]
  --install-deps  Install Ubuntu/Debian build dependencies with apt.
  --docker        Build and launch the Docker + noVNC preview.
  -h, --help      Show this help.
After success, noVNC stays running. Cloud Shell: Web Preview -> Change port -> 6080.
This tests prototypes, not a bootable independent Alphex kernel.
USAGE
}

while (($#)); do
  case "$1" in
    --install-deps) INSTALL_DEPS=1 ;;
    --docker) RUN_DOCKER=1 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

fail() { echo "ERROR: $*" >&2; exit 1; }

install_deps() {
  command -v apt-get >/dev/null 2>&1 || fail "--install-deps requires Ubuntu/Debian with apt-get."
  local -a apt_cmd=(apt-get)
  if [[ "$(id -u)" -ne 0 ]]; then
    command -v sudo >/dev/null 2>&1 || fail "Run as root or install sudo."
    apt_cmd=(sudo apt-get)
  fi
  "${apt_cmd[@]}" update
  "${apt_cmd[@]}" install -y --no-install-recommends build-essential pkg-config libsdl2-dev libsdl2-ttf-dev fonts-dejavu-core python3 python3-venv python3-pip curl ca-certificates
}

cd "$ROOT_DIR"
if (( INSTALL_DEPS )); then
  echo "== Installing dependencies =="
  install_deps
fi

for cmd in make cc pkg-config python3 gcc; do
  command -v "$cmd" >/dev/null 2>&1 || fail "Missing $cmd. Use --install-deps on Ubuntu/Debian."
done
pkg-config --exists sdl2 SDL2_ttf || fail "SDL2 development packages are missing."

python3 - <<'PY'
import sys
if sys.version_info < (3, 10):
    raise SystemExit("Python 3.10+ is required.")
print(f"Python: {sys.version.split()[0]}")
PY

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/alphex-test.XXXXXX")"
DOCKER_NAME="alphex-novnc-test-$$"
DOCKER_STARTED=0
DOCKER_KEEP=0
cleanup() {
  local status=$?
  if (( DOCKER_STARTED && ! DOCKER_KEEP )); then
    echo "== Cleaning up failed noVNC container =="
    docker logs "$DOCKER_NAME" >&2 || true
    docker rm -f "$DOCKER_NAME" >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP_DIR"
  return "$status"
}
trap cleanup EXIT

python3 -m venv "$TMP_DIR/venv"
PY="$TMP_DIR/venv/bin/python"
"$PY" -m pip install --disable-pip-version-check -r research/upup-1b/requirements.txt

echo "== Build and test Desktop, Server and UPUP =="
make clean release
echo "== 1B+ evidence gate self-test =="
"$PY" research/upup-1b/verify_manifest.py --self-test
echo "== Streaming trainer self-test =="
"$PY" research/upup-1b/train_streaming.py --self-test
echo "== Synthetic governor test =="
gcc -O2 -Wall -Wextra -Werror engine/alphex_ml_governor.c -lm -o "$TMP_DIR/alphex_ml_governor"
"$TMP_DIR/alphex_ml_governor" | tee "$TMP_DIR/governor.log"
grep -q "SYNTHETIC SMOKE TEST" "$TMP_DIR/governor.log" || fail "Governor did not identify itself as a synthetic smoke test."

if (( RUN_DOCKER )); then
  command -v docker >/dev/null 2>&1 || fail "Docker CLI is unavailable."
  docker info >/dev/null 2>&1 || fail "Docker daemon is unavailable."
  command -v curl >/dev/null 2>&1 || fail "curl is required."
  IMAGE="alphex-desktop:test"
  PORT="${ALPHEX_NOVNC_PORT:-6080}"
  [[ "$PORT" =~ ^[0-9]+$ ]] || fail "ALPHEX_NOVNC_PORT must be numeric."
  (( PORT >= 2000 && PORT <= 65000 )) || fail "For Cloud Shell, select a port from 2000 through 65000."

  # Classic VNC authentication requires exactly eight ASCII characters.
  VNC_PASSWORD="$(python3 -c 'import secrets,string; a=string.ascii_letters+string.digits; print("".join(secrets.choice(a) for _ in range(8)))')"

  echo "== Build Docker preview =="
  docker build -f packaging/docker/Dockerfile -t "$IMAGE" .
  echo "== 128 MiB headless test =="
  docker run --rm --memory=128m --memory-swap=128m "$IMAGE" --self-test
  docker run --rm --memory=128m --memory-swap=128m "$IMAGE" --benchmark 2

  echo "== Launch noVNC on port $PORT =="
  docker rm -f "$DOCKER_NAME" >/dev/null 2>&1 || true
  docker run -d --name "$DOCKER_NAME" --restart unless-stopped \
    --memory=512m --memory-swap=512m \
    -p "0.0.0.0:${PORT}:6080" \
    -e "VNC_PASSWORD=${VNC_PASSWORD}" \
    "$IMAGE" --novnc >/dev/null
  DOCKER_STARTED=1

  READY=0
  for attempt in $(seq 1 40); do
    RUNNING="$(docker inspect -f '{{.State.Running}}' "$DOCKER_NAME" 2>/dev/null || true)"
    [[ "$RUNNING" == "true" ]] || fail "noVNC container exited before HTTP became ready."
    if curl --fail --silent --output /dev/null "http://127.0.0.1:${PORT}/vnc.html"; then
      READY=1
      break
    fi
    sleep 1
  done
  (( READY == 1 )) || fail "noVNC did not become ready on port $PORT."

  # The HTTP endpoint is live. Preserve the detached container from here on.
  DOCKER_KEEP=1

  IMAGE_BYTES="$(docker image inspect "$IMAGE" --format='{{.Size}}')"
  MAX_BYTES="$((200 * 1024 * 1024))"
  echo "Docker image bytes: $IMAGE_BYTES / $MAX_BYTES (200 MiB target)"
  if (( IMAGE_BYTES > MAX_BYTES )); then
    IMAGE_MIB="$(python3 -c 'import sys; print(f"{int(sys.argv[1]) / (1024 * 1024):.1f}")' "$IMAGE_BYTES")"
    echo "WARNING: Docker preview image is ${IMAGE_MIB} MiB, above the 200 MiB target."
    echo "The noVNC preview will remain running; image-size optimization is a separate task."
  else
    echo "Docker preview image is within the 200 MiB target."
  fi

  echo
  echo "noVNC preview is RUNNING."
  echo "Google Cloud Shell: Web Preview -> Change port -> $PORT."
  echo "VNC password (8 ASCII characters): $VNC_PASSWORD"
  echo "Container: $DOCKER_NAME"
  echo "Stop preview: docker rm -f $DOCKER_NAME"
fi

echo
echo "PASS: selected Alphex prototype checks completed."
echo "LIMIT: these tests do not establish a bootable independent kernel or complete OS."
echo "Binaries: $ROOT_DIR/build/alphex-desktop and $ROOT_DIR/build/alphex-server"
