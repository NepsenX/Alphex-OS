#!/usr/bin/env bash
# Reproducible verification for the current Alphex user-space prototypes.
# This does NOT boot or validate the independent Alphex kernel.
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
INSTALL_DEPS=0
RUN_DOCKER=0

usage() {
  cat <<'USAGE'
Usage: bash scripts/test-alphex.sh [--install-deps] [--docker]

  --install-deps  Install Ubuntu/Debian build dependencies with apt.
  --docker        Also build and test the Docker + noVNC preview.
  -h, --help      Show this help.

This verifies the current Desktop preview, Server profile, UPUP contract,
training-tool self-tests and synthetic governor smoke test. It does not
prove that a bootable independent Alphex kernel exists.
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
  local -a APT=(apt-get)
  if [[ "$(id -u)" -ne 0 ]]; then
    command -v sudo >/dev/null 2>&1 || fail "Run as root or install sudo to use --install-deps."
    APT=(sudo apt-get)
  fi
  "${APT[@]}" update
  "${APT[@]}" install -y --no-install-recommends \
    build-essential pkg-config libsdl2-dev libsdl2-ttf-dev \
    fonts-dejavu-core python3 python3-venv python3-pip curl ca-certificates
}

cd "$ROOT_DIR"

if (( INSTALL_DEPS )); then
  echo "== Installing system dependencies =="
  install_deps
fi

for cmd in make cc pkg-config python3 gcc; do
  command -v "$cmd" >/dev/null 2>&1 || fail "Missing '$cmd'. Re-run with --install-deps on Ubuntu/Debian."
done
pkg-config --exists sdl2 SDL2_ttf || fail "SDL2 development packages are missing. Re-run with --install-deps."

python3 - <<'PY'
import sys
if sys.version_info < (3, 10):
    raise SystemExit("Python 3.10+ is required; CI currently uses Python 3.12.")
print(f"Python: {sys.version.split()[0]}")
PY

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/alphex-test.XXXXXX")"
DOCKER_NAME="alphex-novnc-test-$$"
DOCKER_STARTED=0
DOCKER_KEEP=0
cleanup() {
  local status=$?
  if (( DOCKER_STARTED && ! DOCKER_KEEP )); then
    docker logs "$DOCKER_NAME" >&2 || true
    docker rm -f "$DOCKER_NAME" >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP_DIR"
  return "$status"
}
trap cleanup EXIT

VENV="$TMP_DIR/venv"
python3 -m venv "$VENV"
PY="$VENV/bin/python"
"$PY" -m pip install --disable-pip-version-check -r research/upup-1b/requirements.txt

echo "== Build and test Desktop preview, Server profile and UPUP =="
make clean release

echo "== Validate 1B+ evidence gate self-test =="
"$PY" research/upup-1b/verify_manifest.py --self-test

echo "== Validate bounded-memory streaming trainer self-test =="
"$PY" research/upup-1b/train_streaming.py --self-test

echo "== Validate legacy governor is labeled synthetic =="
gcc -O2 -Wall -Wextra -Werror engine/alphex_ml_governor.c -lm -o "$TMP_DIR/alphex_ml_governor"
"$TMP_DIR/alphex_ml_governor" | tee "$TMP_DIR/governor.log"
grep -q "SYNTHETIC SMOKE TEST" "$TMP_DIR/governor.log" || fail "Governor did not identify itself as a synthetic smoke test."

if (( RUN_DOCKER )); then
  command -v docker >/dev/null 2>&1 || fail "--docker requested, but Docker CLI is unavailable."
  docker info >/dev/null 2>&1 || fail "Docker daemon is unavailable to this environment."
  command -v curl >/dev/null 2>&1 || fail "curl is required for the noVNC endpoint check."
  IMAGE="alphex-desktop:test"
  PORT="${ALPHEX_NOVNC_PORT:-6080}"
  [[ "$PORT" =~ ^[0-9]+$ ]] && (( PORT >= 1 && PORT <= 65535 )) || fail "ALPHEX_NOVNC_PORT must be a TCP port number."
  VNC_PASSWORD="$(python3 -c 'import secrets, string; alphabet = string.ascii_letters + string.digits; print("".join(secrets.choice(alphabet) for _ in range(8)))')"

  echo "== Build Docker Desktop preview =="
  docker build -f packaging/docker/Dockerfile -t "$IMAGE" .
  echo "== Test constrained headless profile (128 MiB) =="
  docker run --rm --memory=128m --memory-swap=128m "$IMAGE" --self-test
  docker run --rm --memory=128m --memory-swap=128m "$IMAGE" --benchmark 2

  echo "== Start and probe noVNC endpoint =="
  docker run -d --name "$DOCKER_NAME" \
    --memory=512m --memory-swap=512m \
    -p "${PORT}:6080" \
    -e "VNC_PASSWORD=${VNC_PASSWORD}" \
    "$IMAGE" --novnc >/dev/null
  DOCKER_STARTED=1
  READY=0
  for attempt in $(seq 1 30); do
    if ! docker inspect -f '{{.State.Running}}' "$DOCKER_NAME" 2>/dev/null | grep -q '^true
fi

echo
echo "PASS: all selected current-repository checks completed."
echo "LIMIT: these tests do not establish a bootable independent kernel or complete OS."
echo "Binaries: $ROOT_DIR/build/alphex-desktop and $ROOT_DIR/build/alphex-server"
; then
      fail "noVNC container exited before its HTTP endpoint became ready."
    fi
    if curl --fail --silent "http://127.0.0.1:${PORT}/vnc.html" >/dev/null; then
      READY=1
      break
    fi
    sleep 1
  done
  (( READY == 1 )) || fail "noVNC did not become ready at http://127.0.0.1:${PORT}/vnc.html"
  curl --fail --silent "http://127.0.0.1:${PORT}/vnc.html" >/dev/null

  echo "== Enforce Docker image size target (200 MiB) =="
  IMAGE_BYTES="$(docker image inspect "$IMAGE" --format='{{.Size}}')"
  MAX_BYTES="$((200 * 1024 * 1024))"
  echo "Docker image bytes: $IMAGE_BYTES / $MAX_BYTES"
  (( IMAGE_BYTES <= MAX_BYTES )) || fail "Docker image exceeds the 200 MiB preview target."

  # Keep the successful GUI container alive after the test runner exits.
  DOCKER_KEEP=1
  echo
  echo "noVNC preview is RUNNING."
  echo "Cloud Shell: open Web Preview -> Change port -> $PORT."
  if [[ -n "${WEB_HOST:-}" ]]; then
    echo "Preview URL: https://${PORT}-${WEB_HOST}/vnc.html"
  else
    echo "Local URL: http://127.0.0.1:${PORT}/vnc.html"
  fi
  echo "VNC password (8 ASCII characters): $VNC_PASSWORD"
  echo "Container: $DOCKER_NAME"
  echo "Stop preview: docker rm -f $DOCKER_NAME"
fi

echo
echo "PASS: all selected current-repository checks completed."
echo "LIMIT: these tests do not establish a bootable independent kernel or complete OS."
echo "Binaries: $ROOT_DIR/build/alphex-desktop and $ROOT_DIR/build/alphex-server"
