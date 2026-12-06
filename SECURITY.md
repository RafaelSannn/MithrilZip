# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in **MithrilZip** (such as path traversal, unsafe archive extraction, symlink/reparse-point bypass, clipboard leakage, or updater validation flaws), please report it privately rather than opening a public issue:

- **Preferred channel:** [GitHub Security Advisories](https://github.com/RafaelSannn/MithrilZip/security/advisories/new) for `RafaelSannn/MithrilZip`.
- **What to include:** affected version, reproduction steps or proof-of-concept archive, expected vs. actual behavior, and platform details (Windows/Linux).

Reports are acknowledged as soon as possible and fixes are coordinated before public disclosure.

## Build Integrity & Installer Verification

- **Clean CI builds only:** Official Windows x64 binaries (`MithrilZip.exe`, `MithrilZip-Setup-win-x64.exe`, and the uninstaller) are built exclusively via GitHub Actions from the public source repository (`.github/workflows/release.yml`). Maintainers do not upload locally compiled binaries to GitHub Releases, and the repository owner (`RafaelSannn`) acts as Committer, Reviewer, and Approver for official releases.
- **Privacy & network behavior:** MithrilZip does not collect telemetry, analytics, or personal data, and does not transfer user files over the network. The only network activity is the optional built-in updater, which queries the official GitHub Releases API over HTTPS to check for newer stable versions.
- **Checksum verification:** Every release publishes `SHA256SUMS.txt` alongside the installer. On Windows, the built-in updater verifies the expected file length and SHA-256 digest against GitHub Release metadata before launching Setup.
- **Code signing preparation (SignPath Foundation):** Applying for free open-source code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org). Existing and prior 0.6.x releases are **not yet Authenticode-signed** until onboarding is approved and enabled in the release workflow. Once active, the updater's strict Authenticode policy (planned for activation in `0.8.0`) will verify both a trusted OS certificate chain and the expected publisher subject without pinning a static certificate thumbprint.

## Supported Versions

Security fixes target the latest minor release (`0.6.x`). Users are encouraged to keep the integrated updater enabled or verify downloads against the latest release `SHA256SUMS.txt`.
