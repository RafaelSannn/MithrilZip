# MithrilZip 0.11.3 — Hybrid Engine Benchmarks

Reproducible performance measurements comparing MithrilZip's **Hybrid Engine** (`#[forbid(unsafe_code)]` pure-Rust backends: lock-free parallel `.zip` with `rayon` + `flate2`/`zlib-rs` + `crc32fast`, single-pass `.tar.*` / `.gz` / `.bz2` / `.xz` / `.zst` / `.lz4` / `.br` with `BombGuardReader`, benchmark-gated `.7z`, and seek-based `.iso`/`.udf`, `.deb`, `.cab`) against `7zz` and KDE `ark -b`.

## Hardware & Software Environment

- **OS:** CachyOS Linux
- **Kernel:** `7.4.0-6-cachyos`
- **CPU:** AMD Ryzen 7 5700X 8-Core Processor (8 cores / 16 logical threads)
- **RAM:** 15.5 GiB
- **MithrilZip:** `MithrilZip 0.11.3` (`--release --locked`, `strip = true`, `lto = "thin"`, `codegen-units = 1` — binary size **`16.64 MiB`** / `17,445,248` bytes)
- **Rust:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- **7-Zip:** `7-Zip (z) 26.06 (x64)` (`Threads:16, ASM`)
- **Ark:** `ark 26.12.0`
- **Build profile:** `cargo build --locked --release --example bench_engine` (`lto = "thin"`, `codegen-units = 1`)
- **Methodology:** Deterministic synthetic corpus generated from a fixed PRNG seed in `/tmp/mithrilzip-bench` (cleaned on exit). Every engine runs **1 warmup + 5 timed runs** into a fresh empty directory; median, min, and max are reported below.

## Measured Results (`v0.11.3`)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/benchmark-light.svg">
    <img src="assets/benchmark-light.svg" width="860" alt="MithrilZip v0.11.3 Hybrid Engine benchmark comparison">
  </picture>
</p>

| Scenario | MithrilZip Native | `7zz 26.06` | Ark (`ark -b`) | Speedup vs `7zz` | Speedup vs `ark` |
| --- | --- | --- | --- | ---: | ---: |
| **1. Cold listing** (10,000 files, `.zip`, 6.3 MiB packed) | **7.9 ms** (min 7.8 / max 8.5) | **72.6 ms** (min 72.5 / max 72.9) | N/A | **9.20×** | N/A |
| **2. Small-file extract** (5,000 files, ~100 MiB raw, 17.9 MiB `.zip`) | **42.9 ms** (min 42.7 / max 43.4) | **288.1 ms** (min 287.3 / max 290.1) | **404.7 ms** (min 401.9 / max 405.5) | **6.71×** | **9.43×** |
| **3A. Large extract `.zip`** (16 files, 256 MiB raw, 42.2 MiB `.zip`) | **29.0 ms** (min 27.9 / max 29.5) | **521.9 ms** (min 520.0 / max 524.2) | **416.5 ms** (min 415.4 / max 419.5) | **17.99×** | **14.36×** |
| **3B. Large extract `.tar.zst`** (16 files, 256 MiB raw, 41.2 MiB `.tar.zst`) | **166.9 ms** (min 164.5 / max 172.3) | **255.4 ms** (min 248.1 / max 260.6) | **344.3 ms** (min 340.9 / max 359.3) | **1.53×** | **2.06×** |
| **4. Quick Preview** (50 reads inside 5,000-entry `.zip`) | **1.3 ms** (min 1.3 / max 1.6) | **151.1 ms** (min 150.7 / max 153.2) | N/A | **112.44×** | N/A |
| **5. Cold listing `.7z`** (10,000 files, solid LZMA2, 3.5 MiB) | **10.4 ms** (min 10.3 / max 10.7) | **39.3 ms** (min 39.1 / max 39.5) | N/A | **3.77×** | N/A |
| **6A. Quick Preview `.7z` (non-solid)** (25 reads, 500-entry LZMA2, 2.7 MiB) | **6.9 ms** (min 6.6 / max 6.9) | **23.6 ms** (min 23.0 / max 24.3) | N/A | **3.43×** | N/A |
| **6B. Quick Preview `.7z` (solid)** (5 reads, 1,000-entry solid LZMA2, 9.4 MiB) | **686.0 ms** (min 676.1 / max 696.0) | **666.0 ms** (min 660.5 / max 669.7) | N/A | **0.97×** | N/A |
| **7A. Solid extract `.7z`** (1,000 files, 64 MiB raw solid LZMA2, 9.4 MiB packed) | **468.4 ms** (min 467.1 / max 482.9) | **368.3 ms** (min 357.0 / max 376.9) | N/A | **0.79×** | N/A |
| **7B. Non-solid extract `.7z`** (500 files, 16 MiB raw LZMA2, 2.7 MiB packed) | **14.7 ms** (min 14.4 / max 15.2) | **96.2 ms** (min 95.8 / max 97.0) | N/A | **6.54×** | N/A |

### Notes & Honest Caveats

- **End-to-end safety included:** MithrilZip's extraction timings include full Zip-Slip/symlink/hardlink/conflict validation, `BombGuardReader`, CRC-32 verification, and post-extraction staging tree verification (`verify()`).
- **Single-pass `.tar.zst` (`extract_direct`):** In `v0.10.0`, 256 MiB `.tar.zst` took `274.1 ms` (`0.92×` vs `7zz`) because extraction read the compressed stream twice. Single-pass `extract_direct` cut that to **`166.9 ms`** (**`1.53×` vs `7zz`**, **`2.06×` vs `ark -b`**).
- **Benchmark-gated `.7z` routing:** Pure-Rust `.7z` listing (**`3.77×`**), non-solid preview (**`3.43×`**), and non-solid extraction (**`6.54×`**) are significantly faster than spawning `7zz`, while solid LZMA2 extraction (`0.79×`) and deep solid preview (`0.97×`) trail `7zz`'s ASM LZMA2 decoder. Therefore `Auto` mode automatically delegates solid `.7z` extraction, single blocks above 8 MiB packed, and deep solid previews (> 4 MiB scan budget) to `7zz`.
- **Zero-spawn Quick Preview:** MithrilZip caches the in-memory ZIP Central Directory (`ZipArchiveMetadata`, zero open file handles) and seeks straight to the target entry without spawning any subprocess — **~0.026 ms per preview** across a 5,000-entry archive (**112.44× faster than `7zz x -so`**).
- **Coverage gap:** Native seek-based `.iso`/`.udf`, `.deb`, and `.cab` are not yet included in `scripts/benchmark.sh`, so no benchmark numbers are claimed for them.

## Stream Codecs (`v0.10.0` baseline): `.gz`, `.bz2`, `.xz`

Single 48 MiB synthetic text payload, `--release`, best of 3 runs, extraction via `mithrilzip --batch-cli` (Pure-Rust) vs `7zz x` (same machine as above):

| Format (packed) | MithrilZip Pure-Rust | `7zz` | Native / `7zz` | Peak RSS (native / `7zz`) |
| --- | ---: | ---: | ---: | ---: |
| `.gz` (23.0 MiB) | **213 ms** | 225 ms | **0.95×** (1.06× faster) | 12 MiB / 12 MiB |
| `.bz2` (14.5 MiB) | 2290 ms | **595 ms** | 3.85× slower | 12 MiB / 12 MiB |
| `.xz` (17.1 MiB) | 1135 ms | **348 ms** | 3.26× slower | 17 MiB / 12 MiB |

Because the single-threaded pure-Rust `.xz` (`lzma-rust2`) and `.bz2` (`bzip2`/`libbz2-rs-sys`) decoders are >3× slower than multi-threaded `7zz` on large inputs, `.xz`/`.bz2` (and their `.tar.*` aliases) above **8 MiB packed** are automatically routed to `7zz`; smaller ones stay Pure-Rust (zero process spawn). `.gz`, `.zst`, `.lz4`, and `.br` stay Pure-Rust at any size.

## How to Reproduce

```bash
./scripts/benchmark.sh
```

Optional environment variables:

- `MITHRILZIP_BENCH_RUNS=5` — number of timed runs per engine (after 1 warmup).
- `MITHRILZIP_BENCH_DIR=/tmp/mithrilzip-bench` — scratch directory (auto-removed on exit).
- `MITHRILZIP_7ZIP=/path/to/7zz` — explicit `7zz` / `7z` executable path.
