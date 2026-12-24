# Contributing to MithrilZip

Thank you for your interest in contributing to **MithrilZip**. Keep pull requests focused, well-tested, and aligned with the project's architecture and privacy principles.

## Project Rules (Non-Negotiable)

1. **MIT license & permissive dependencies only:** New crates must use MIT, Apache-2.0, BSD, Zlib, or BSL-1.0 compatible licenses and pass `cargo audit`.
2. **Zero telemetry:** Never add analytics, tracking beacons, automatic background uploads, or unrequested network calls. The only permitted network call is the optional, user-controlled GitHub Releases update check.
3. **Zero `unsafe` in the native archive engine:** All code in `src/archive/backend.rs`, `src/archive/native_zip.rs`, and `src/archive/native_tar.rs` must remain 100% safe Rust. Platform-specific FFI belongs strictly inside dedicated `#[cfg(...)]` boundaries (`src/platform.rs`, `src/associations/`, `src/window_chrome.rs`, `src/clipboard.rs`).
4. **Cross-platform parity:** Changes must compile cleanly and pass `clippy -D warnings` on both Windows and Linux (`x86_64`), respecting `glibc >= 2.35` compatibility on Linux.
5. **Localization (i18n):** Any new user-facing string in `src/i18n.rs` must be translated in all three supported languages: **English (EN)**, **Brazilian Portuguese (PT-BR)**, and **Spanish (ES)**.
6. **Public repository cleanliness:** Keep `MITHRILZIP_OVERLAY_DIR` strictly generic (see [docs/dev.md](docs/dev.md)); never commit proprietary branding, private assets, or personal file paths.

## Branching & Pull Request Workflow

- Fork or branch from `main` using a descriptive branch name (`feat/...`, `fix/...`, `docs/...`).
- Keep commits atomic with conventional commit prefixes (`feat:`, `fix:`, `docs:`, `refactor:`, `test:`).
- Add unit or integration tests for bug fixes and new archive/UI behaviors (especially edge cases: path traversal, symlinks, cancellation, multi-volume archives, or cross-platform paths).

## Local Validation Checklist

Run the full quality gate before opening a PR:

```bash
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --no-default-features --lib --tests -- -D warnings
cargo test --locked --all-targets
```

For performance changes touching `src/archive/`, also run the reproducible benchmark suite and include before/after numbers in your PR description:

```bash
./scripts/benchmark.sh
```

See [docs/dev.md](docs/dev.md) for Linux/Windows build prerequisites, packaging scripts, and architecture notes.
