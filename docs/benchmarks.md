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
| **1. Cold listing** (10,000 files, `.zip`, 6.3 MiB packed) | **8.5 ms** (min 8.0 / max 8.8) | **72.9 ms** (min 72.6 / max 75.3) | N/A | **8.61×** | N/A |
| **2. Small-file extract** (5,000 files, ~100 MiB raw, 17.9 MiB `.zip`) | **43.5 ms** (min 42.3 / max 52.0) | **296.3 ms** (min 285.7 / max 297.7) | **402.6 ms** (min 398.4 / max 426.4) | **6.81×** | **9.25×** |
| **3A. Large extract `.zip`** (16 files, 256 MiB raw, 42.2 MiB `.zip`) | **28.4 ms** (min 27.2 / max 31.3) | **523.4 ms** (min 522.5 / max 531.5) | **422.4 ms** (min 416.5 / max 433.4) | **18.45×** | **14.89×** |
| **3B. Large extract `.tar.zst`** (16 files, 256 MiB raw, 41.2 MiB `.tar.zst`) | **172.6 ms** (min 168.2 / max 173.8) | **246.5 ms** (min 244.8 / max 251.2) | **341.1 ms** (min 340.1 / max 352.9) | **1.43×** | **1.98×** |
| **4. Quick Preview** (50 reads inside 5,000-entry `.zip`) | **1.3 ms** (min 1.2 / max 1.3) | **154.0 ms** (min 152.0 / max 155.9) | N/A | **120.59×** | N/A |
| **5. Cold listing `.7z`** (10,000 files, solid LZMA2, 3.5 MiB) | **10.6 ms** (min 10.4 / max 10.8) | **39.2 ms** (min 38.9 / max 39.3) | N/A | **3.70×** | N/A |
| **6A. Quick Preview `.7z` (non-solid)** (25 reads, 500-entry LZMA2, 2.7 MiB) | **6.8 ms** (min 6.6 / max 7.3) | **24.4 ms** (min 23.0 / max 25.3) | N/A | **3.62×** | N/A |
| **6B. Quick Preview `.7z` (solid)** (5 reads, 1,000-entry solid LZMA2, 9.4 MiB) | **675.7 ms** (min 635.6 / max 726.3) | **639.7 ms** (min 629.7 / max 711.7) | N/A | **0.95×** | N/A |
| **7A. Solid extract `.7z`** (1,000 files, 64 MiB raw solid LZMA2, 9.4 MiB packed) | **461.3 ms** (min 445.8 / max 484.7) | **354.8 ms** (min 346.9 / max 367.0) | N/A | **0.77×** | N/A |
| **7B. Non-solid extract `.7z`** (500 files, 16 MiB raw LZMA2, 2.7 MiB packed) | **14.7 ms** (min 14.6 / max 15.0) | **96.1 ms** (min 95.6 / max 97.1) | N/A | **6.52×** | N/A |
| **8A. Cold listing `.iso`** (500 files, ISO 9660/Joliet/RR, 31.7 MiB) | **0.7 ms** (min 0.7 / max 0.8) | **2.5 ms** (min 2.5 / max 2.7) | N/A | **3.68×** | N/A |
| **8B. Extract `.iso`** (500 files, 32 MiB ISO 9660, 31.7 MiB) | **21.6 ms** (min 21.0 / max 22.8) | **17.8 ms** (min 17.1 / max 24.1) | N/A | **0.82×** | N/A |
| **8C. Quick Preview `.iso`** (25 seek reads, 32 MiB ISO 9660) | **0.7 ms** (min 0.7 / max 0.7) | **19.6 ms** (min 19.1 / max 19.8) | N/A | **26.99×** | N/A |
| **9A. Cold listing `.deb`** (250 files inside `data.tar.gz`, 3.9 MiB packed) | **13.4 ms** (min 13.3 / max 13.7) | **30.0 ms** (min 29.9 / max 30.3) | N/A | **2.24×** | N/A |
| **9B. Extract `.deb`** (250 files, 16 MiB raw `data.tar.gz`, 3.9 MiB packed) | **32.4 ms** (min 32.0 / max 32.5) | **30.8 ms** (min 30.2 / max 31.1) | N/A | **0.95×** | N/A |
| **9C. Quick Preview `.deb`** (10 reads inside 16 MiB `data.tar.gz`) | **59.3 ms** (min 58.5 / max 66.9) | **302.8 ms** (min 300.5 / max 304.1) | N/A | **5.11×** | N/A |
| **10A. Cold listing `.cab`** (64 files, solid MSZIP, 1.5 MiB) | **0.1 ms** (min 0.1 / max 0.1) | **0.9 ms** (min 0.9 / max 0.9) | N/A | **6.99×** | N/A |
| **10B. Extract `.cab` (`<= 8` files, native)** (8 files, 8 MiB raw MSZIP, 1.5 MiB packed) | **47.2 ms** (min 46.5 / max 47.8) | **19.8 ms** (min 19.3 / max 19.8) | N/A | **0.42×** | N/A |
| **10C. Extract `.cab` (`> 8` files, `7zz` fallback)** (64 files, 8 MiB raw solid MSZIP, 1.5 MiB packed) | **24.9 ms** (min 24.8 / max 25.0) | **20.2 ms** (min 20.0 / max 20.8) | N/A | **0.81×** | N/A |

### Notes & Honest Caveats

- **End-to-end safety included:** MithrilZip's extraction timings include full Zip-Slip/symlink/hardlink/conflict validation, `BombGuardReader`, CRC-32 verification, and post-extraction staging tree verification (`verify()`).
- **Single-pass `.tar.zst` (`extract_direct`):** In `v0.10.0`, 256 MiB `.tar.zst` took `274.1 ms` (`0.92×` vs `7zz`) because extraction read the compressed stream twice. Single-pass `extract_direct` cut that to **`172.6 ms`** (**`1.43×` vs `7zz`**, **`1.98×` vs `ark -b`**).
- **Benchmark-gated `.7z` routing:** Pure-Rust `.7z` listing (**`3.70×`**), non-solid preview (**`3.62×`**), and non-solid extraction (**`6.52×`**) are significantly faster than spawning `7zz`, while solid LZMA2 extraction (`0.77×`) and deep solid preview (`0.95×`) trail `7zz`'s ASM LZMA2 decoder. Therefore `Auto` mode automatically delegates solid `.7z` extraction, single blocks above 8 MiB packed, and deep solid previews (> 4 MiB scan budget) to `7zz`.
- **Zero-spawn Quick Preview:** MithrilZip caches the in-memory ZIP Central Directory (`ZipArchiveMetadata`, zero open file handles) and seeks straight to the target entry without spawning any subprocess — **~0.026 ms per preview** across a 5,000-entry archive (**120.59× faster than `7zz x -so`**).
- **Phase 5 containers (`.iso`, `.deb`, `.cab`):**
  - **`.iso` (ISO 9660/Joliet/RR):** Native cold listing is **`3.68×`** faster (`0.7 ms` vs `2.5 ms`) and seek-based Quick Preview is **`26.99×`** faster (`0.7 ms` vs `19.6 ms`); full 32 MiB extraction is near parity (`21.6 ms` vs `17.8 ms`, `0.82×`, including post-extract verification).
  - **`.deb` (`ar` + `data.tar.gz`):** Native listing is **`2.24×`** faster (`13.4 ms` vs `30.0 ms`), Quick Preview is **`5.11×`** faster (`59.3 ms` vs `302.8 ms`), and full extraction is at parity (`32.4 ms` vs `30.8 ms`, `0.95×`, including `control/*`, `debian-binary`, and verification).
  - **`.cab` (MSZIP):** Native cold listing is **`6.99×`** faster (`0.1 ms` vs `0.9 ms`), and `> 8`-file solid extraction cleanly delegates to `7zz` (`24.9 ms` vs `20.2 ms`, `0.81×`). However, **native solid MSZIP extraction at 8 files × 1 MiB (`47.2 ms` vs `19.8 ms`, `0.42×`) loses to `7zz`** because `cab` 0.6 re-decompresses the solid folder from the start for each file ($O(N^2)$). **Recommendation:** lower `CAB_SOLID_FOLDER_MAX_FILES_NATIVE` from `8` to `1–2` for compressed solid folders (keeping Store folders, listing, and single-file previews native).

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
