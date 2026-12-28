# ⚡ Alphex-Kernel

> **A modular, Linux-LTS-based kernel configuration and optimization blueprint engineered specifically for legacy and ultra-low-spec devices.**

Rather than reinventing a monolithic kernel from scratch, **Alphex-Kernel** combines the proven stability and hardware compatibility of **Linux LTS** with a **composable, part-by-part optimization architecture** inspired by the best open-source kernel engineering ideas across the Linux ecosystem.

---

## 🧩 Modular Architecture ("Many Parts → One Kernel")

Each subsystem lives in its own independent configuration fragment under `kernel/configs/`. This makes **Alphex-Kernel** easy to audit, benchmark, swap, and tune without breaking the rest of the kernel.

```mermaid
flowchart TB
    LTS["Linux LTS Base Source"] --> P1["Part 1: Minimal Core<br/>01-minimal-core.config"]
    LTS --> P2["Part 2: Memory Engine<br/>02-memory-efficiency.config"]
    LTS --> P3["Part 3: Scheduler & Latency<br/>03-scheduler-latency.config"]
    LTS --> P4["Part 4: Storage & I/O<br/>04-storage-io.config"]
    LTS --> P5["Part 5: Security & Stability<br/>05-security-trim.config"]
    LTS --> P6["Part 6: Drivers & Hardware<br/>06-drivers-hardware.config"]
    P1 & P2 & P3 & P4 & P5 & P6 --> MERGE["merge_config.sh<br/>(build-alphex-kernel.sh)"]
    MERGE --> OUT["⚡ Alphex-Kernel Image"]
```

---

## 🔬 The 6 Core Parts

| Part | File | What It Does | Open-Source Inspiration |
| :--- | :--- | :--- | :--- |
| **1. Minimal Core** | `configs/01-minimal-core.config` | Trims unnecessary debug symbols, legacy subsystems, and unused features to shrink kernel size and boot time. | Alpine Linux & minimal embedded Linux builds |
| **2. Memory Engine** | `configs/02-memory-efficiency.config` | Enables **MGLRU** (Multi-Gen LRU), **zram** (`zstd` + writeback), **zswap**, **THP (`madvise`)**, **KSM**, and **PSI** so 1–8 GB RAM systems stay responsive under heavy multitasking. | Android Low Memory Killer / ChromeOS MGLRU / zram tuning |
| **3. Scheduler & CPU** | `configs/03-scheduler-latency.config` | Configures responsive desktop scheduling (`PREEMPT_DYNAMIC`), tickless idle (`NO_HZ_IDLE`), `HZ_300`, `SCHED_AUTOGROUP`, and modern CPU frequency scaling (`schedutil`, Intel/AMD p-state). | Linux `EEVDF`, Liquorix / XanMod / CachyOS latency ideas |
| **4. Storage & I/O** | `configs/04-storage-io.config` | Enables **BFQ** (ideal for spinning HDDs & slow eMMC) and **Kyber** (for SSDs/NVMe), plus lightweight filesystems (`ext4`, `f2fs`, `squashfs`). | Desktop Linux HDD/eMMC responsiveness tuning |
| **5. Security & Stability** | `configs/05-security-trim.config` | High-end hardening (`SECCOMP`, `FORTIFY_SOURCE`, `HARDENED_USERCOPY`, `INIT_ON_ALLOC`, `AppArmor`, `Landlock`, KASLR) + hang/lockup recovery (`PANIC_TIMEOUT`), while stripping heavy debug bloat. | Hardened enterprise LTS defaults |
| **6. Drivers & Hardware** | `configs/06-drivers-hardware.config` | Modular loadable drivers for Intel/AMD graphics, common Wi-Fi & Ethernet chipsets, SATA/NVMe/eMMC storage, USB/HID, and Intel HDA/Realtek audio. | Debian / Fedora / Arch LTS hardware compatibility |

---

## 🚧 Future Experimental Parts (Planned)

Ideas we plan to explore and benchmark as separate opt-in fragments/patches:

- **Part 6 — Smart Foreground Boost:** Userspace daemon leveraging **PSI** (`/proc/pressure/memory`) + `cgroups v2` to automatically deprioritize idle browser tabs when memory pressure rises.
- **Part 7 — Optional BORE Scheduler Patch:** Community-maintained Burst-Oriented Response Enhancer patch for interactive desktop smoothness.
- **Part 8 — Hardware-Specific Profiles:** Separate config overlays for **Ultra-Low-Spec (1–2 GB RAM)**, **Legacy Laptop (2–4 GB RAM)**, and **Revival Workstation (4–8 GB RAM)**.
- **Part 9 — Reproducible CI Builds:** Automated GitHub Actions workflow to build, test, and benchmark each kernel revision.

---

## 🛠️ How to Use the Build Blueprint

> [!NOTE]
> The build script is a **reference blueprint** for compiling on a Linux host with standard kernel build dependencies (`gcc`, `make`, `bison`, `flex`, `libssl-dev`, `libelf-dev`, `bc`).

```bash
# Inspect what the script will do (safe dry-run, no compilation)
./kernel/scripts/build-alphex-kernel.sh --dry-run

# On a Linux build machine with source extracted at ./linux-lts:
./kernel/scripts/build-alphex-kernel.sh --source ./linux-lts
```

---

## 📜 Disclaimer

**Alphex-Kernel** is an active design and engineering blueprint in its early stage. Always benchmark changes on target hardware before adopting any configuration in production or commercial deployments.
