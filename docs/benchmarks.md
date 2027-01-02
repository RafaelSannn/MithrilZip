# MithrilZip 0.10.0 — Hybrid Engine Benchmarks

Reproducible performance measurements comparing MithrilZip's **Hybrid Engine** (`ArchiveBackend`: lock-free parallel pure-Rust `.zip` with `rayon` + `flate2`/`zlib-rs` + `crc32fast`, and streaming `.tar` / `.tar.gz` / `.tar.bz2` / `.tar.xz` / `.tar.zst` / `.gz` / `.bz2` / `.xz` / `.zst` with `BombGuardReader`) against `7zz` and KDE `ark -b`.

## Hardware & Software Environment

- **OS:** CachyOS Linux
- **Kernel:** `7.4.0-6-cachyos`
- **CPU:** AMD Ryzen 7 5700X 8-Core Processor (8 cores / 16 logical threads)
- **RAM:** 15.5 GiB
- **MithrilZip:** `MithrilZip 0.10.0` (`--release --locked`, `strip = true`, `lto = "thin"`, `codegen-units = 1` — binary size **`14.66 MiB`** / `15,370,496` bytes)
- **Rust:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- **7-Zip:** `7-Zip (z) 26.06 (x64)` (`Threads:16, ASM`)
- **Ark:** `ark 26.12.0`
- **Build profile:** `cargo build --locked --release --example bench_engine` (`lto = "thin"`, `codegen-units = 1`)
- **Methodology:** Deterministic synthetic corpus generated from a fixed PRNG seed in `/tmp/mithrilzip-bench` (cleaned on exit). Every engine runs **1 warmup + 5 timed runs** into a fresh empty directory; median, min, and max are reported below.

## Measured Results (`v0.10.0`)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/benchmark-light.svg">
    <img src="assets/benchmark-light.svg" width="860" alt="MithrilZip v0.10.0 Hybrid Engine benchmark comparison">
  </picture>
</p>

| Scenario | MithrilZip Native | `7zz 26.06` | Ark (`ark -b`) | Speedup vs `7zz` | Speedup vs `ark` |
| --- | --- | --- | --- | ---: | ---: |
| **1. Cold listing** (10,000 files, `.zip`, 6.3 MiB packed) | **8.0 ms** (min 7.8 / max 8.1) | **73.6 ms** (min 73.4 / max 74.7) | N/A | **9.21×** | N/A |
| **2. Small-file extract** (5,000 files, ~100 MiB raw, 17.9 MiB `.zip`) | **42.9 ms** (min 42.4 / max 44.1) | **291.2 ms** (min 290.3 / max 291.7) | **413.3 ms** (min 409.1 / max 414.2) | **6.78×** | **9.62×** |
| **3A. Large extract `.zip`** (16 files, 256 MiB raw, 42.2 MiB `.zip`) | **31.0 ms** (min 30.4 / max 34.0) | **520.9 ms** (min 520.4 / max 523.4) | **418.6 ms** (min 411.9 / max 422.0) | **16.79×** | **13.49×** |
| **3B. Large extract `.tar.zst`** (16 files, 256 MiB raw, 41.2 MiB `.tar.zst`) | **274.1 ms** (min 272.5 / max 275.6) | **251.5 ms** (min 249.3 / max 287.1) | **357.2 ms** (min 355.3 / max 357.9) | **0.92×** | **1.30×** |
| **4. Quick Preview** (50 reads inside 5,000-entry `.zip`) | **1.3 ms** (min 1.3 / max 1.4) | **151.9 ms** (min 150.5 / max 154.0) | N/A | **116.09×** | N/A |

### Notes & Honest Caveats

- **End-to-end safety included:** MithrilZip's extraction timings include `Engine::open` + full Zip-Slip/symlink/hardlink/conflict validation + `BombGuardReader` + CRC-32 verification + post-extraction staging tree verification (`verify()`).
- **Zero-spawn Quick Preview:** MithrilZip caches the in-memory ZIP Central Directory (`ZipArchiveMetadata`, zero open file handles) and seeks straight to the target entry without spawning any subprocess — **~0.026 ms per preview** across a 5,000-entry archive (**116.09× faster than `7zz x -so`**).
- **Single-pass `.tar.zst` caveat:** In Scenario 3B, `extract-native` performs full `Engine::open` (streaming listing + header validation) followed by `Engine::extract` (streaming extraction + output verification), reading the compressed Zstd stream twice end-to-end (~137 ms per pass). That makes `7zz` slightly faster in raw CLI wall time (**0.92×**), while MithrilZip still beats `ark -b` (**1.30×**) and avoids `7zz`'s temporary `.tar` extraction step in the GUI.

## Stream Codecs (`v0.10.0`): `.gz`, `.bz2`, `.xz`

Single 48 MiB synthetic text payload, `--release`, best of 3 runs, extraction via `mithrilzip --batch-cli` (Pure-Rust) vs `7zz x` (same machine as above):

| Format (packed) | MithrilZip Pure-Rust | `7zz` | Native / `7zz` | Peak RSS (native / `7zz`) |
| --- | ---: | ---: | ---: | ---: |
| `.gz` (23.0 MiB) | **213 ms** | 225 ms | **0.95×** (1.06× faster) | 12 MiB / 12 MiB |
| `.bz2` (14.5 MiB) | 2290 ms | **595 ms** | 3.85× slower | 12 MiB / 12 MiB |
| `.xz` (17.1 MiB) | 1135 ms | **348 ms** | 3.26× slower | 17 MiB / 12 MiB |

Because the single-threaded pure-Rust `.xz` (`lzma-rust2`) and `.bz2` (`bzip2`/`libbz2-rs-sys`) decoders are >3× slower than multi-threaded `7zz` on large inputs, `.xz`/`.bz2` (and their `.tar.*` aliases) above **8 MiB packed** are automatically routed to `7zz`; smaller ones stay Pure-Rust (zero process spawn). `.gz` and `.zst` stay Pure-Rust at any size.

## How to Reproduce

```bash
./scripts/benchmark.sh
```

Optional environment variables:

- `MITHRILZIP_BENCH_RUNS=5` — number of timed runs per engine (after 1 warmup).
- `MITHRILZIP_BENCH_DIR=/tmp/mithrilzip-bench` — scratch directory (auto-removed on exit).
- `MITHRILZIP_7ZIP=/path/to/7zz` — explicit `7zz` / `7z` executable path.
