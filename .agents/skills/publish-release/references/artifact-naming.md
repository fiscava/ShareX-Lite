# ShareX-Lite Release Artifact Naming & Payload Reference

- **Tag:** `vX.Y.Z`
- **GitHub Release Title:** `ShareX-Lite X.Y.Z`

## Required Release Assets

### Windows

| Artifact | Purpose |
| --- | --- |
| `ShareX-Lite-X.Y.Z-setup-x64.exe` | Windows x64 installer |
| `ShareX-Lite-X.Y.Z-portable-x64.zip` | Windows x64 portable archive |
| `ShareX-Lite-X.Y.Z-setup-arm64.exe` | Windows ARM64 installer |
| `ShareX-Lite-X.Y.Z-portable-arm64.zip` | Windows ARM64 portable archive |

### macOS

| Artifact | Purpose |
| --- | --- |
| `ShareX-Lite-X.Y.Z-macos-arm64.dmg` | macOS Apple Silicon disk image (ad-hoc signed by default) |
| `ShareX-Lite-X.Y.Z-macos-arm64.zip` | macOS Apple Silicon `.app` archive (ad-hoc signed by default) |

macOS ARM64 packages are built and packaged on hosted `macos-latest` inside `.github/workflows/build.yml` (ad-hoc signed when `MACOS_CERTIFICATE` is unset; Developer ID signed and notarized when configured). When a hosted macOS runner acquisition outage interrupts a tag run, `run-release-sequence.sh --monitor` reruns failed jobs until macOS succeeds and the draft release is assembled with all platforms.

### Linux

| Artifact | Purpose |
| --- | --- |
| `ShareX-Lite-X.Y.Z-linux-x64.tar.gz` | Linux x64 tarball |
| `ShareX-Lite-X.Y.Z-linux-x64.deb` | Debian/Ubuntu x64 package |
| `ShareX-Lite-X.Y.Z-linux-x64.rpm` | Fedora/RHEL x64 package |
| `ShareX-Lite-X.Y.Z-linux-x64.AppImage` | Linux x64 AppImage |
| `ShareX-Lite-X.Y.Z-linux-arm64.tar.gz` | Linux ARM64 tarball |
| `ShareX-Lite-X.Y.Z-linux-arm64.deb` | Debian/Ubuntu ARM64 package |
| `ShareX-Lite-X.Y.Z-linux-arm64.rpm` | Fedora/RHEL ARM64 package |
| `ShareX-Lite-X.Y.Z-linux-arm64.AppImage` | Linux ARM64 AppImage |

## Rust Binary Payload Checklist

A packaged ShareX-Lite release folder ships:

- `sharex` (`sharex.exe` on Windows)
- `sharex-trigger` (`sharex-trigger.exe` on Windows)
- `ffmpeg` (`ffmpeg.exe` on Windows) in portable/AppImage/macOS bundles (`.deb`/`.rpm` depend on the distro `ffmpeg` package)
- `LICENSE.txt` and `Licenses/ThirdPartyNotices.txt` (plus `Licenses/FFmpeg_license.txt` when FFmpeg is bundled)
- `Portable` (empty marker file at the root of `ShareX-Lite-X.Y.Z-portable-<arch>.zip` so ShareX-Lite stores settings in `ShareX/` beside the executable)

## GitHub Release Body Format

```markdown
**Changelog:** https://github.com/fiscava/ShareX-Lite/blob/vX.Y.Z/CHANGELOG.md

> **macOS note:** macOS builds are ad-hoc signed (not Apple Developer signed or notarized). On first launch, right-click the app and choose **Open** (or allow it in **System Settings > Privacy & Security**).

| File | SHA256 |
| --- | --- |
| ShareX-Lite-X.Y.Z-linux-arm64.AppImage | `<sha256>` |
| ShareX-Lite-X.Y.Z-portable-x64.zip | `<sha256>` |
...
```
