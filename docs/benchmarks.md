# MithrilZip 0.9.0 — Hybrid Engine Benchmarks

Reproducible performance measurements comparing MithrilZip's **Hybrid Engine** (`ArchiveBackend`: lock-free parallel pure-Rust `.zip` with `rayon` + `flate2`/`zlib-rs` + `crc32fast`, and single-pass streaming `.tar`/`.tar.gz`/`.tar.zst` with `tar` + `zstd`) against `7zz` and KDE `ark -b`.

## Hardware & Software Environment

- **OS:** CachyOS Linux
- **Kernel:** `7.3.9-1-cachyos`
- **CPU:** AMD Ryzen 7 5700X 8-Core Processor (16 logical threads)
- **RAM:** 15.5 GiB
- **Rust:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- **7-Zip:** `7-Zip (z) 26.06 (x64)` (`Threads:16, ASM`)
- **Ark:** `ark 26.12.0`
- **Build profile:** `cargo build --locked --release --example bench_engine` (`lto = "thin"`, `codegen-units = 1`)
- **Methodology:** Deterministic synthetic corpus generated from a fixed PRNG seed in `/tmp/mithrilzip-bench` (cleaned on exit). Every engine runs **1 warmup + 5 timed runs** into a fresh empty directory; median, min, and max are reported below.

## Measured Results

| Scenario | MithrilZip Native | 7zz | Ark (`ark -b`) | Speedup vs `7zz` | Speedup vs `ark` |
| --- | --- | --- | --- | --- | --- |
| **1. Cold listing** (10,000 files, `.zip`, 6.3 MiB packed) | **8.8 ms** (min 8.4 / max 9.1) | **71.7 ms** (min 71.3 / max 71.9) | N/A | **8.16x** | N/A |
| **2. Small-file extract** (5,000 files, ~100 MiB raw, 17.9 MiB `.zip`) | **44.8 ms** (min 43.6 / max 46.2) | **285.8 ms** (min 285.2 / max 287.1) | **376.5 ms** (min 374.9 / max 378.7) | **6.39x** | **8.41x** |
| **3A. Large extract `.zip`** (16 files, 256 MiB raw, 42.2 MiB `.zip`) | **32.7 ms** (min 31.1 / max 37.2) | **520.6 ms** (min 519.7 / max 525.4) | **411.1 ms** (min 409.3 / max 415.1) | **15.90x** | **12.56x** |
| **3B. Large extract `.tar.zst`** (16 files, 256 MiB raw, 41.2 MiB `.tar.zst`) | **271.4 ms** (min 266.2 / max 272.8) | **242.8 ms** (min 238.2 / max 245.5) | **337.8 ms** (min 336.0 / max 338.6) | **0.89x** | **1.24x** |
| **4. Quick Preview** (50 reads inside 5,000-entry `.zip`) | **1.4 ms** (min 1.3 / max 1.6) | **175.6 ms** (min 173.4 / max 178.2) | N/A | **122.43x** | N/A |

### Notes on the Numbers

- **End-to-end safety included:** MithrilZip's extraction timings include `Engine::open` + full Zip-Slip/symlink/conflict validation + CRC-32 verification + post-extraction staging tree verification (`verify()`).
- **Zero-spawn Quick Preview:** MithrilZip caches the in-memory ZIP Central Directory (`ZipArchiveMetadata`, zero open file handles) and seeks straight to the target entry without spawning any subprocess — **0.028 ms per preview** across a 5,000-entry archive (**122.4x faster than `7zz x -so`**).
- **Single-pass `.tar.zst` note:** In Scenario 3B, `extract-native` performs full `Engine::open` (streaming listing + header validation) followed by `Engine::extract` (streaming extraction + output verification), reading the compressed Zstd stream twice end-to-end (~135 ms per pass), while still beating `ark -b` (**1.24x**) and avoiding `7zz`'s temporary `.tar` extraction step when opening in the GUI.

## How to Reproduce

```bash
./scripts/benchmark.sh
```

Optional environment variables:

- `MITHRILZIP_BENCH_RUNS=5` — number of timed runs per engine (after 1 warmup).
- `MITHRILZIP_BENCH_DIR=/tmp/mithrilzip-bench` — scratch directory (auto-removed on exit).
- `MITHRILZIP_7ZIP=/path/to/7zz` — explicit `7zz` / `7z` executable path.

## Stream Codecs (0.10.0): `.gz`, `.bz2`, `.xz`

Single 48 MiB synthetic text payload, `--release`, best of 3 runs, extraction via `mithrilzip --batch-cli` (Pure-Rust) vs `7zz x` (same machine as above):

| Format (packed) | MithrilZip Pure-Rust | `7zz` | Native / `7zz` | Peak RSS (native / `7zz`) |
| --- | --- | --- | --- | --- |
| `.gz` (23.0 MiB) | 213 ms | 225 ms | 0.95x | 12 MiB / 12 MiB |
| `.bz2` (14.5 MiB) | 2290 ms | 595 ms | 3.85x | 12 MiB / 12 MiB |
| `.xz` (17.1 MiB) | 1135 ms | 348 ms | 3.26x | 17 MiB / 12 MiB |

Because the single-threaded pure-Rust `.xz`/`.bz2` decoders are >3x slower than multi-threaded `7zz` on large inputs, `.xz`/`.bz2` (and their `.tar.*` aliases) above **8 MiB packed** are routed to `7zz`; smaller ones stay native (no process spawn). `.gz` stays native at any size.
