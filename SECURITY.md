# Security Policy

## Supported Versions

Security fixes target the latest minor release (**`0.11.x`**). Users are encouraged to keep the optional built-in updater enabled or manually verify downloads against `SHA256SUMS.txt` from the latest [GitHub Release](https://github.com/RafaelSannn/MithrilZip/releases).

## Reporting a Vulnerability

If you discover a security vulnerability in **MithrilZip** (such as Zip Slip / path traversal, symlink or hardlink escape, zip-bomb OOM/disk exhaustion, clipboard leakage, subprocess escape, or updater integrity flaws), please report it privately rather than opening a public issue:

- **Preferred channel:** [GitHub Security Advisories](https://github.com/RafaelSannn/MithrilZip/security/advisories/new) for `RafaelSannn/MithrilZip`.
- **What to include:** affected version, reproduction steps or a minimal proof-of-concept archive, expected vs. actual behavior, and platform details (Windows/Linux).

Reports are acknowledged as soon as possible and fixes are coordinated prior to public disclosure.

## Extraction & Engine Safety Guarantees

- **Zero `unsafe` in the native Hybrid Engine:** All pure-Rust archive backends (`src/archive/backend.rs`, `native_zip.rs`, `native_tar.rs`, `native_7z.rs`, `native_iso.rs`, `native_deb.rs`, `native_cab.rs`) enforce `#[forbid(unsafe_code)]`.
- **Path traversal & special-entry defense:** Both native and `7zz` extraction paths reject `..` traversal, absolute paths, `\\?\` and Windows drive prefixes (`C:`), `NUL` bytes, Windows reserved device names, Alternate Data Streams (`:`), symlinks/hardlinks/reparse points, and FIFOs/device nodes. Every extraction stages into an isolated temporary directory, runs post-extraction verification (`verify()`), and propagates Windows Mark-of-the-Web (`Zone.Identifier`) onto extracted files before publishing.
- **Decompression-bomb & forged-header guards:** Quick Preview enforces hard byte caps (512 KiB for text, 12 MiB for images) and kills child processes immediately on cap or cancellation. Native decoders enforce `BombGuardReader` (250:1 ratio cap after 64 MiB output, 64 GiB hard ceiling, reset per entry in `.cab`), truncation checks, and CRC-32 verification; the Linux tarball updater also enforces an unpacked size cap (`384 MiB`).
- **Clean process lifetime:** External `7z`/`7zz` child processes are bound via Windows Job Objects (`KILL_ON_JOB_CLOSE`) and Linux `PR_SET_PDEATHSIG` to prevent orphan/zombie processes on cancel or crash.

## Build Integrity, Privacy & Code Signing Policy

- **Clean CI builds only:** Official Windows (`MithrilZip-Setup-win-x64.exe`) and Linux (`MithrilZip-<ver>-linux-x64.AppImage`, `MithrilZip-<ver>-linux-x64.tar.gz`) releases are built exclusively from this public repository through GitHub Actions (`.github/workflows/release.yml`), without manually uploaded local binaries. Repository owner (`RafaelSannn`) acts as Committer, Reviewer, and Approver for official releases.
- **Zero telemetry:** MithrilZip does not collect telemetry, analytics, crash reports, or personal data, and never transmits user files over the network. The only network activity is the optional built-in updater, which queries the official GitHub Releases API over HTTPS to check for newer stable versions and downloads an update **only when the user explicitly clicks update** (or opts into automatic updates).
- **Mandatory SHA-256 verification:** Every release publishes a unified `SHA256SUMS.txt`. Before applying any update (AppImage atomic swap, `~/.local/` tarball swap, or Windows Setup), the updater strictly verifies the downloaded artifact against `SHA256SUMS.txt` and aborts cleanly without touching the current installation on any mismatch.
- **Code signing policy:** Applying for free open-source code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Current releases are **not yet Authenticode-signed**, so Windows SmartScreen may show a warning for new releases until signing is active — always verify the installer hash against `SHA256SUMS.txt` on the official GitHub Release page. Once approved, Authenticode signing will run directly inside `.github/workflows/release.yml` and strict publisher-subject verification will be enforced in the Windows updater.
