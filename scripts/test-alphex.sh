#!/usr/bin/env bash
set -Eeuo pipefail
ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
INSTALL_DEPS=0
RUN_DOCKER=0
while (($#)); do
  case "$1" in
    --install-deps) INSTALL_DEPS=1 ;;
    --docker) RUN_DOCKER=1 ;;
    -h|--help) echo "Usage: bash scripts/test-alphex.sh [--install-deps] [--docker]"; exit 0 ;;
    *) echo "Unknown option: $1" >&2; exit 2 ;;
  esac
  shift
done
fail() { echo "ERROR: $*" >&2; exit 1; }
if (( INSTALL_DEPS )); then
  command -v apt-get >/dev/null 2>&1 || fail "Ubuntu/Debian package manager required."
  APT="apt-get"
  if [[ "$(id -u)" -ne 0 ]]; then APT="sudo apt-get"; fi
  $APT update
  $APT install -y --no-install-recommends build-essential pkg-config curl ca-certificates openssl \
    libgtk-3-dev libwebkit2gtk-4.1-dev libxkbcommon-dev libxcb-render0-dev \
    libxcb-shape0-dev libxcb-xfixes0-dev libgl1-mesa-dev
  if ! command -v cargo >/dev/null 2>&1; then
    if ! command -v rustup >/dev/null 2>&1; then
      curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
    fi
  fi
fi
cd "$ROOT_DIR"
if [[ -f "$HOME/.cargo/env" ]]; then source "$HOME/.cargo/env"; fi
command -v cargo >/dev/null 2>&1 || fail "Rust stable missing; run with --install-deps."
if command -v rustup >/dev/null 2>&1; then rustup component add rustfmt; fi
cargo fmt --all
cargo test --workspace --all-targets
cargo build --workspace --release
cargo run -p alphex-desktop -- --self-test
cargo run -p alphex-server -- --self-test
cargo run -p bloodd -- --self-test
cargo run -p blood-cli -- --self-test
cargo run -p alphex-app -- --self-test
cargo run -p blood-browser -- --self-test
if (( RUN_DOCKER )); then
  command -v docker >/dev/null 2>&1 || fail "Docker CLI unavailable."
  docker info >/dev/null 2>&1 || fail "Docker daemon unavailable."
  IMAGE="alphex-rust:test"
  PORT="$(printenv ALPHEX_NOVNC_PORT 2>/dev/null || true)"
  if [[ -z "$PORT" ]]; then PORT=6080; fi
  [[ "$PORT" =~ ^[0-9]+$ ]] || fail "Port must be numeric."
  (( PORT >= 2000 && PORT <= 65000 )) || fail "Port outside allowed test range."
  VNC_PASSWORD="$(openssl rand -hex 4 | cut -c1-8)"
  CONTAINER="alphex-rust-novnc-$$"
  docker build -f packaging/docker/Dockerfile -t "$IMAGE" .
  docker rm -f "$CONTAINER" >/dev/null 2>&1 || true
  docker run -d --name "$CONTAINER" --restart unless-stopped --memory=768m --memory-swap=768m \
    -p "0.0.0.0:$PORT:6080" -e "VNC_PASSWORD=$VNC_PASSWORD" "$IMAGE" --novnc >/dev/null
  READY=0
  for attempt in $(seq 1 45); do
    RUNNING="$(docker inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || true)"
    [[ "$RUNNING" == "true" ]] || fail "noVNC container exited before HTTP readiness."
    if curl --fail --silent --output /dev/null "http://127.0.0.1:$PORT/vnc.html"; then READY=1; break; fi
    sleep 1
  done
  if (( READY != 1 )); then
    docker logs "$CONTAINER" >&2 || true
    docker rm -f "$CONTAINER" >/dev/null 2>&1 || true
    fail "noVNC did not become ready."
  fi
  echo "Cloud Shell Web Preview port: $PORT"
  echo "VNC password: $VNC_PASSWORD"
  echo "Container: $CONTAINER"
  echo "Stop preview: docker rm -f $CONTAINER"
fi
echo "PASS: Rust workspace checks completed."
echo "NOTE: tests do not establish a bootable independent kernel."
