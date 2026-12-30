# Alphex OS

**An independent, ASI-native operating system. Two editions. One kernel.**

Alphex is designed as the compute, memory, communication, orchestration and execution foundation for advanced autonomous intelligence. It is not a conventional consumer operating system with an AI assistant added later. ASI is the long-term engineering target, not a capability currently delivered by this repository.

## Editions

| Edition | Primary role |
|---|---|
| **Alphex Desktop** | Visual ASI workstation for runtime observation, experiments, simulation, diagnostics and operator inspection. |
| **Alphex Server** | Headless execution fabric for multi-node compute, accelerator orchestration, telemetry, persistent state, checkpointing and recovery. |

Both editions share one independent kernel, native ABI, capability model, Alphex Driver Interface (ADI), Co-Model / UPUP contracts and system services. There is no third Mobile edition.

## Independent kernel

Alphex is not based on Debian/Ubuntu and does not boot an upstream Linux kernel. It owns its boot flow, kernel core, native ABI, scheduler, IPC, capability enforcement, ADI and system services. Selected Linux-origin source may be ported only after per-file license, provenance and portability review. Linux application compatibility is a separate user-space subsystem.

The first kernel milestone is x86_64 UEFI boot in QEMU with serial diagnostics, memory-map validation, allocator, interrupts/timer, task scheduling and isolated IPC. That milestone is not complete yet.

## Co-Model / UPUP

**UPUP = Ultimate Processor Unit Program.** The user-defined “glass” between exposed hardware telemetry and the ASI runtime. It reads only signals provided by approved ADI drivers; normalizes CPU/GPU/NPU/memory/storage/network observations; feeds specialist estimators; and gives AARI/DSA short-lived advisory hints. The kernel remains authoritative and independently enforces permissions, ownership, quotas and safe execution.

UPUP is not a physical processor and cannot see unexposed internal hardware state. The current C v1 work is a data contract and validator, not a live sensor or scheduler integration. See [UPUP architecture](docs/UPUP-CO-MODEL.md).

## ML and 1B+ data goal

The earlier resource governor is a synthetic smoke-test, not a trained kernel controller. The previous 50,000-sample resource predictor did not beat the persistence baseline on most held-out metrics and was not promoted. The new research program sets a target of at least 1B unique, deduplicated, valid telemetry observations with usable labels for one prediction target. A manifest gate checks data rights, privacy, deduplication, target coverage, shard hashes and holdout evidence. A bounded-memory reference trainer is included; no 1B+ training run has been completed.

See [training program](research/upup-1b/README.md) and the [five-hour data research brief](AARI-5H-AGENT-BRIEF.md).

## Current development status — read before making claims

- **Kernel:** architecture and roadmap defined; no bootable independent kernel implementation yet.
- **Desktop:** SDL2 user-space shell preview; not the native compositor or a booted Alphex OS.
- **Server:** headless profile smoke test; not a bootable Server OS.
- **UPUP:** C v1 observation/hint contract and unit tests; no live ADI hardware providers or kernel integration yet.
- **AARI / DSA:** research prototypes and specifications; not production autonomous kernel controllers.
- **1B+ training:** evidence gate and single-host reference trainer; no billion-row corpus has been approved, staged or trained in this commit.

Docker/noVNC is a UI test harness sharing the host kernel; it does not boot Alphex.

## Run the current verification suite

On Ubuntu / Google Cloud Shell, run:

```bash
bash scripts/test-alphex.sh --install-deps
```

To also build the Docker preview, test its constrained headless profile, and launch the browser-accessible noVNC desktop (when Docker is available):

```bash
bash scripts/test-alphex.sh --docker
```

After all checks pass, the script intentionally leaves the noVNC container running and prints its eight-character VNC password. In Cloud Shell, open **Web Preview → Change port → 6080**. Stop the preview with the exact `docker rm -f <container-name>` command printed by the script.

The script tests the repository's current user-space previews and research tools. Passing it does **not** mean the independent kernel is bootable or that either full OS edition is complete.

## Build the current user-space prototypes

Install a C compiler, Make, pkg-config, SDL2 and SDL2_ttf development headers:

```bash
make clean release
build/alphex-desktop --window
build/alphex-server --self-test
make test-upup
```

For 1B+ training tooling checks:

```bash
python research/upup-1b/verify_manifest.py --self-test
python -m pip install -r research/upup-1b/requirements.txt
python research/upup-1b/train_streaming.py --self-test
```

See [architecture](ARCHITECTURE.md), [ASI principles](docs/ASI-OS-PRINCIPLES.md), [kernel status](kernel/README.md), [roadmap](docs/NATIVE-OS-ROADMAP.md) and [source reuse policy](docs/CODE-REUSE-POLICY.md).
