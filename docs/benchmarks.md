# MithrilZip 0.11.4 — Hybrid Engine Benchmarks

Reproducible performance measurements comparing MithrilZip's **Hybrid Engine** (`#[forbid(unsafe_code)]` pure-Rust backends: lock-free parallel `.zip` with `rayon` + `flate2`/`zlib-rs` + `crc32fast`, single-pass `.tar.*` / `.gz` / `.bz2` / `.xz` / `.zst` / `.lz4` / `.br` with `BombGuardReader`, benchmark-gated `.7z`, and seek-based `.iso`/`.udf`, `.deb`, `.cab`) against `7zz` and KDE `ark -b`.

## Hardware & Software Environment

- **OS:** CachyOS Linux
- **Kernel:** `7.4.0-6-cachyos`
- **CPU:** AMD Ryzen 7 5700X 8-Core Processor (8 cores / 16 logical threads)
- **RAM:** 15.5 GiB
- **MithrilZip:** `MithrilZip 0.11.4` (`--release --locked`, `strip = true`, `lto = "thin"`, `codegen-units = 1` — binary size **`16.64 MiB`** / `17,445,248` bytes)
- **Rust:** `rustc 1.99.1 (58cf8f9c3 2026-10-13)`
- **7-Zip:** `7-Zip (z) 26.06 (x64)` (`Threads:16, ASM`)
- **Ark:** `ark 26.12.0`
- **Build profile:** `cargo build --locked --release --example bench_engine` (`lto = "thin"`, `codegen-units = 1`)
- **Methodology:** Deterministic synthetic corpus generated from a fixed PRNG seed in `/tmp/mithrilzip-bench` (cleaned on exit). Every engine runs **1 warmup + 5 timed runs** into a fresh empty directory; median, min, and max are reported below.

## Measured Results (`v0.11.4`)

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/benchmark-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/benchmark-light.svg">
    <img src="assets/benchmark-light.svg" width="860" alt="MithrilZip v0.11.4 Hybrid Engine benchmark comparison">
  </picture>
</p>

| Scenario | MithrilZip Native | `7zz 26.06` | Ark (`ark -b`) | Speedup vs `7zz` | Speedup vs `ark` |
| --- | --- | --- | --- | ---: | ---: |
| **1. Cold listing** (10,000 files, `.zip`, 6.3 MiB packed) | **8.0 ms** (min 7.9 / max 8.4) | **72.9 ms** (min 72.7 / max 73.2) | N/A | **9.09×** | N/A |
| **2. Small-file extract** (5,000 files, ~100 MiB raw, 17.9 MiB `.zip`) | **43.1 ms** (min 41.8 / max 45.0) | **287.8 ms** (min 287.6 / max 290.5) | **408.2 ms** (min 404.0 / max 421.1) | **6.68×** | **9.48×** |
| **3A. Large extract `.zip`** (16 files, 256 MiB raw, 42.2 MiB `.zip`) | **29.7 ms** (min 28.5 / max 31.0) | **520.3 ms** (min 517.9 / max 533.0) | **411.4 ms** (min 409.4 / max 414.5) | **17.49×** | **13.83×** |
| **3B. Large extract `.tar.zst`** (16 files, 256 MiB raw, 41.2 MiB `.tar.zst`) | **160.2 ms** (min 159.2 / max 160.4) | **250.3 ms** (min 248.1 / max 259.4) | **350.7 ms** (min 348.6 / max 393.0) | **1.56×** | **2.19×** |
| **4. Quick Preview** (50 reads inside 5,000-entry `.zip`) | **1.3 ms** (min 1.2 / max 1.4) | **154.0 ms** (min 152.6 / max 154.4) | N/A | **119.38×** | N/A |
| **5. Cold listing `.7z`** (10,000 files, solid LZMA2, 3.5 MiB) | **10.7 ms** (min 10.5 / max 10.9) | **39.7 ms** (min 39.4 / max 40.4) | N/A | **3.71×** | N/A |
| **6A. Quick Preview `.7z` (non-solid)** (25 reads, 500-entry LZMA2, 2.7 MiB) | **7.0 ms** (min 6.7 / max 7.2) | **25.2 ms** (min 24.5 / max 25.4) | N/A | **3.62×** | N/A |
| **6B. Quick Preview `.7z` (solid)** (5 reads, 1,000-entry solid LZMA2, 9.4 MiB) | **685.9 ms** (min 675.8 / max 716.1) | **629.9 ms** (min 626.5 / max 635.4) | N/A | **0.92×** | N/A |
| **7A. Solid extract `.7z`** (1,000 files, 64 MiB raw solid LZMA2, 9.4 MiB packed) | **455.1 ms** (min 439.2 / max 461.5) | **350.1 ms** (min 344.0 / max 355.4) | N/A | **0.77×** | N/A |
| **7B. Non-solid extract `.7z`** (500 files, 16 MiB raw LZMA2, 2.7 MiB packed) | **15.0 ms** (min 14.6 / max 15.3) | **95.6 ms** (min 95.0 / max 95.8) | N/A | **6.38×** | N/A |
| **8A. Cold listing `.iso`** (500 files, ISO 9660/Joliet/RR, 31.7 MiB) | **0.7 ms** (min 0.7 / max 0.7) | **2.6 ms** (min 2.5 / max 2.7) | N/A | **3.95×** | N/A |
| **8B. Extract `.iso`** (500 files, 32 MiB ISO 9660, 31.7 MiB) | **20.1 ms** (min 20.0 / max 21.4) | **18.2 ms** (min 17.9 / max 18.7) | N/A | **0.91×** | N/A |
| **8C. Quick Preview `.iso`** (25 seek reads, 32 MiB ISO 9660) | **0.7 ms** (min 0.7 / max 0.8) | **19.5 ms** (min 19.2 / max 20.4) | N/A | **27.83×** | N/A |
| **9A. Cold listing `.deb`** (250 files inside `data.tar.gz`, 3.9 MiB packed) | **13.5 ms** (min 13.4 / max 13.7) | **30.2 ms** (min 29.8 / max 30.5) | N/A | **2.24×** | N/A |
| **9B. Extract `.deb`** (250 files, 16 MiB raw `data.tar.gz`, 3.9 MiB packed) | **32.5 ms** (min 31.7 / max 32.9) | **30.6 ms** (min 30.3 / max 30.9) | N/A | **0.94×** | N/A |
| **9C. Quick Preview `.deb`** (10 reads inside 16 MiB `data.tar.gz`) | **58.5 ms** (min 58.0 / max 59.0) | **300.0 ms** (min 299.2 / max 300.6) | N/A | **5.13×** | N/A |
| **10A. Cold listing `.cab`** (64 files, solid MSZIP, 1.5 MiB) | **0.1 ms** (min 0.1 / max 0.2) | **0.9 ms** (min 0.9 / max 1.1) | N/A | **6.73×** | N/A |
| **10B. Extract `.cab` (8 files, solid MSZIP, `7zz` fallback)** (8 files, 8 MiB raw MSZIP, 1.5 MiB packed) | **24.6 ms** (min 24.6 / max 24.6) | **19.1 ms** (min 18.8 / max 19.4) | N/A | **0.78×** | N/A |
| **10C. Extract `.cab` (64 files, solid MSZIP, `7zz` fallback)** (64 files, 8 MiB raw solid MSZIP, 1.5 MiB packed) | **24.8 ms** (min 24.8 / max 24.9) | **19.7 ms** (min 19.6 / max 20.0) | N/A | **0.80×** | N/A |

### Notes & Honest Caveats

- **End-to-end safety included:** MithrilZip's extraction timings include full Zip-Slip/symlink/hardlink/conflict validation, `BombGuardReader`, CRC-32 verification, and post-extraction staging tree verification (`verify()`).
- **Single-pass `.tar.zst` (`extract_direct`):** In `v0.10.0`, 256 MiB `.tar.zst` took `274.1 ms` (`0.92×` vs `7zz`) because extraction read the compressed stream twice. Single-pass `extract_direct` cut that to **`160.2 ms`** (**`1.56×` vs `7zz`**, **`2.19×` vs `ark -b`**).
- **Benchmark-gated `.7z` routing:** Pure-Rust `.7z` listing (**`3.71×`**), non-solid preview (**`3.62×`**), and non-solid extraction (**`6.38×`**) are significantly faster than spawning `7zz`, while solid LZMA2 extraction (`0.77×`) and deep solid preview (`0.92×`) trail `7zz`'s ASM LZMA2 decoder. Therefore `Auto` mode automatically delegates solid `.7z` extraction, single blocks above 8 MiB packed, and deep solid previews (> 4 MiB scan budget) to `7zz`.
- **Zero-spawn Quick Preview:** MithrilZip caches the in-memory ZIP Central Directory (`ZipArchiveMetadata`, zero open file handles) and seeks straight to the target entry without spawning any subprocess — **~0.026 ms per preview** across a 5,000-entry archive (**119.38× faster than `7zz x -so`**).
- **Phase 5 containers (`.iso`, `.deb`, `.cab`):**
  - **`.iso` (ISO 9660/Joliet/RR):** Native cold listing is **`3.95×`** faster (`0.7 ms` vs `2.6 ms`) and seek-based Quick Preview is **`27.83×`** faster (`0.7 ms` vs `19.5 ms`); full 32 MiB extraction is near parity (`20.1 ms` vs `18.2 ms`, `0.91×`, including post-extract verification).
  - **`.deb` (`ar` + `data.tar.gz`):** Native listing is **`2.24×`** faster (`13.5 ms` vs `30.2 ms`), Quick Preview is **`5.13×`** faster (`58.5 ms` vs `300.0 ms`), and full extraction is at parity (`32.5 ms` vs `30.6 ms`, `0.94×`, including `control/*`, `debian-binary`, and verification).
  - **`.cab` (MSZIP):** Native cold listing is **`6.73×`** faster (`0.1 ms` vs `0.9 ms`). In `v0.11.4`, `CAB_SOLID_FOLDER_MAX_FILES_NATIVE` was lowered from `8` to `1` for compressed solid folders (MSZIP/LZX) because `cab` 0.6 re-decompresses a solid folder from byte 0 per `read_file()` call ($O(N^2)$). Single-file extraction, `Store` folders, listing, and Quick Preview remain 100% native, while extracting `>= 2` files from a compressed solid folder delegates in a single pass to `7zz` — cutting 8-file solid MSZIP extraction from `47.2 ms` (`0.42×`) down to **`24.6 ms`** (**`0.78×`**), matching the 64-file solid case (`24.8 ms`, `0.80×`).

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
