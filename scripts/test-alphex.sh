#!/usr/bin/env bash
set -Eeuo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
INSTALL_DEPS=0
RUN_DOCKER=0

while (($#)); do
  case "$1" in
    --install-deps) INSTALL_DEPS=1 ;;
    --docker) RUN_DOCKER=1 ;;
    -h|--help)
      echo "Usage: bash scripts/test-alphex.sh [--install-deps] [--docker]"
      exit 0
      ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done

fail() {
  echo "ERROR: $*" >&2
  exit 1
}

if (( INSTALL_DEPS )); then
  command -v apt-get >/dev/null 2>&1 || fail "Ubuntu/Debian package manager required."
  if [[ "$(id -u)" -eq 0 ]]; then
    apt-get update
    apt-get install -y --no-install-recommends build-essential pkg-config curl ca-certificates openssl \
      libgtk-3-dev libwebkit2gtk-4.1-dev libxkbcommon-dev libxcb-render0-dev \
      libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
  else
    command -v sudo >/dev/null 2>&1 || fail "sudo is required to install native dependencies."
    sudo apt-get update
    sudo apt-get install -y --no-install-recommends build-essential pkg-config curl ca-certificates openssl \
      libgtk-3-dev libwebkit2gtk-4.1-dev libxkbcommon-dev libxcb-render0-dev \
      libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
  fi
  if ! command -v cargo >/dev/null 2>&1; then
    if ! command -v rustup >/dev/null 2>&1; then
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
    fi
  fi
fi

cd "$ROOT_DIR"
if [[ -f "$HOME/.cargo/env" ]]; then source "$HOME/.cargo/env"; fi
command -v cargo >/dev/null 2>&1 || fail "Rust stable missing; run with --install-deps."
command -v rustup >/dev/null 2>&1 && rustup component add rustfmt

echo "=== Alphex build environment ==="
df -h "$ROOT_DIR" | tail -n 1 || true
if command -v free >/dev/null 2>&1; then free -h || true; fi

echo
echo "=== 1/4: Check Rust formatting ==="
cargo fmt --all -- --check

echo
echo "=== 2/4: Run workspace tests ==="
cargo test --workspace --all-targets

echo
echo "=== 3/4: Build optimized release binaries (single build) ==="
cargo build --workspace --release

BIN_DIR="$ROOT_DIR/target/release"
run_self_test() {
  local binary="$1"
  local path="$BIN_DIR/$binary"
  [[ -x "$path" ]] || fail "release binary missing or not executable: $path"
  echo "--- $binary --self-test"
  "$path" --self-test
}

echo
echo "=== 4/4: Test the already-built release binaries ==="
run_self_test "alphex-desktop"
run_self_test "alphex-server"
run_self_test "bloodd"
run_self_test "blood"
run_self_test "alphex-app"
run_self_test "blood-browser"

if (( RUN_DOCKER )); then
  echo
  echo "=== Build the precompiled Alphex noVNC runtime image ==="
  command -v docker >/dev/null 2>&1 || fail "Docker CLI unavailable."
  docker info >/dev/null 2>&1 || fail "Docker daemon unavailable."

  IMAGE="alphex-rust:1.2.0"
  PORT="$(printenv ALPHEX_NOVNC_PORT 2>/dev/null || true)"
  if [[ -z "$PORT" ]]; then PORT=6080; fi
  [[ "$PORT" =~ ^[0-9]+$ ]] || fail "Port must be numeric."
  (( PORT >= 2000 && PORT <= 65000 )) || fail "Port outside allowed test range."

  for binary in alphex-desktop alphex-server bloodd blood alphex-app blood-browser; do
    [[ -x "$BIN_DIR/$binary" ]] || fail "Cannot package missing binary: $binary"
  done

  VNC_PASSWORD="$(openssl rand -hex 4 | cut -c1-8)"
  CONTAINER="alphex-rust-novnc-$$"

  # The Dockerfile only copies these prebuilt binaries; it never runs Cargo.
  docker build -q -f packaging/docker/Dockerfile -t "$IMAGE" .

  docker rm -f "$CONTAINER" >/dev/null 2>&1 || true
  docker run -d --name "$CONTAINER" --restart unless-stopped \
    -p "0.0.0.0:$PORT:6080" \
    -e "VNC_PASSWORD=$VNC_PASSWORD" \
    "$IMAGE" --novnc >/dev/null

  READY=0
  for attempt in $(seq 1 60); do
    RUNNING="$(docker inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || true)"
    if [[ "$RUNNING" != "true" ]]; then
      docker logs "$CONTAINER" >&2 || true
      fail "noVNC container exited before HTTP readiness."
    fi
    if curl --fail --silent --output /dev/null "http://127.0.0.1:$PORT/vnc.html"; then
      READY=1
      break
    fi
    sleep 1
  done

  if (( READY != 1 )); then
    docker logs "$CONTAINER" >&2 || true
    docker rm -f "$CONTAINER" >/dev/null 2>&1 || true
    fail "noVNC did not become ready."
  fi

  echo
  echo "ALPHEX_NOVNC=READY"
  echo "Cloud Shell Web Preview port: $PORT"
  echo "VNC password: $VNC_PASSWORD"
  echo "Container: $CONTAINER"
  echo "Stop preview: docker rm -f $CONTAINER"
fi

echo
echo "PASS: Alphex tests, release build and component self-tests completed."
echo "NOTE: This previews Alphex user-space on the host Linux kernel; it is not a bootable OS image."
