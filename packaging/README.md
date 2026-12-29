# `packaging/` — distribution templates

Per-platform package templates for the `jian` CLI. Templates carry leading
`# TEMPLATE:` comments describing placeholders such as `@@VERSION@@` and
`@@SHA256_*@@` that a release job substitutes before publishing.

## Portable archive channel

| Path | Channel | Substitutions |
| --- | --- | --- |
| `homebrew/jian.rb` | Homebrew tap (`zseven-w/tap`) | `@@VERSION@@`, `@@SHA256_MAC_ARM@@`, `@@SHA256_LINUX_X86@@`, `@@SHA256_LINUX_ARM@@` (no Intel macOS slot; see formula header) |
| `winget/manifests/jian.installer.yaml` | winget-pkgs (`ZSevenW.Jian`) | `@@VERSION@@`, `@@SHA256_WIN_X86@@` |
| `winget/manifests/jian.locale.en-US.yaml` | winget-pkgs | `@@VERSION@@` |
| `winget/manifests/jian.yaml` | winget-pkgs | `@@VERSION@@` |
| `install.sh` | Linux `curl \| sh` installer | None — runtime OS/arch detection |

### How release archives are built

`.github/workflows/release.yml` is triggered by a `v*` tag or manual
`workflow_dispatch`. It builds unsigned archives for:

- `x86_64-unknown-linux-gnu`
- `aarch64-unknown-linux-gnu`
- `aarch64-apple-darwin`
- `x86_64-pc-windows-msvc`

Each archive contains `jian` and the standalone `jian-ui-test` at the root
(with `.exe` on Windows), `LICENSE`, `README.md`, the testing guide, scenarios,
component catalog and skills, matching the assumptions in `install.sh` and the
Homebrew template. The workflow uploads assets to a draft GitHub Release.

**Not wired in this repository:** a release script that downloads the archives,
computes checksums, substitutes every `@@…@@` placeholder, and opens PRs to
Homebrew/winget/install buckets is not committed here. Template substitution
and package-manager publication are therefore not verified end-to-end by this
checkout. `install.sh` is a Linux-only installer; macOS and Windows users are
expected to use Homebrew / winget or build from source. It can be hosted at a
stable URL such as `get.jian.dev`, but that hosting is outside this repository.

## Native installer configs

| Path | Channel | Substitutions |
| --- | --- | --- |
| `macos/Info.plist.in` | `cargo bundle --release` (.app) | `@@VERSION@@`, `@@SUFEED_URL@@`, `@@SU_PUBLIC_ED_KEY@@` |
| `macos/generate-icns.sh` | macOS icon-set generator | source PNG path |
| `macos/appcast.xml.tmpl` | Sparkle update feed | `@@VERSION@@`, `@@VERSION_BUILD@@`, `@@PUB_DATE@@`, `@@DOWNLOAD_URL@@`, `@@DOWNLOAD_LENGTH@@`, `@@EDDSA_SIGNATURE@@`, `@@RELEASE_NOTES_URL@@`, `@@MINIMUM_SYSTEM_VERSION@@` |
| `windows/wix/main.wxs.tmpl` | `cargo wix` (MSI) | `@@VERSION@@`, `@@UPGRADE_GUID@@` |
| `linux/jian.desktop` | `.desktop` launcher entry | none |
| `linux/jian.mime.xml` | shared-mime-info `.op` registration | none |
| `linux/install-mime.sh` | post-install xdg-mime registration | `--system` flag |
| `linux/build-appimage.sh` | AppImage build (linuxdeploy) | `APPIMAGE_UPDATE_URL` env var |
| `icon/AppIcon-source.png` | 1024×1024 source for platform icon sets | source asset |

`cargo bundle` / `cargo wix` / `cargo deb` metadata lives in
`crates/jian-cli/Cargo.toml` under `[package.metadata.bundle]`,
`[package.metadata.wix]`, and `[package.metadata.deb]`.

## Implementation and verification status

| Task | What is in the repository | Verification status |
| --- | --- | --- |
| C1 macOS .app bundle | `Info.plist.in` + `package.metadata.bundle` | Config present; signed/notarized bundle build is not part of release workflow |
| C2 Windows MSI | WiX template + metadata | Template present; MSI build/signing not automated or verified |
| C3 Linux AppImage + .deb | AppImage script + deb metadata | Scripts/config present; built and installed artifacts not verified |
| C4 App icons | Icon generator + desktop entry | Source/generator present; per-target icon build not run here |
| C5 macOS deep link receiver | Apple-Event receiver in `jian-host-desktop` | Receiver code implemented; installed-app URL-scheme flow not verified |
| C6 Windows deep link receiver | Per-user named-pipe receiver in `jian-host-desktop` | Receiver code implemented; end-to-end Windows install flow not verified locally |
| C7 Linux MIME install | `install-mime.sh` + MIME XML | Script present; post-install `xdg-mime` check not run here |
| C8 macOS Sparkle | Info.plist keys + appcast template | Feed template present; signing/feed publication not configured |
| C9 updater backend | `GitHubReleasesUpdater` behind `jian-host-desktop/updater` | Backend code exists behind the feature; default CLI release build does not enable `updater`, and no release update flow was verified |
| C10 Linux AppImageUpdate | AppImage script env hook | Script present; zsync/update feed not verified |

The Apple-Event and Windows receiver implementations live in
`crates/jian-host-desktop/src/apple_event_receiver.rs` and
`crates/jian-host-desktop/src/win_deeplink_receiver.rs`; OS-level release
installers and signing remain release-engineering follow-ups.

## Why per-target SHA256 placeholders for Homebrew

Homebrew resolves `Hardware::CPU.arm?` / `intel?` and `OS.mac?` / `OS.linux?`
at install time and picks the matching URL + sha256. The single formula ships
three `(url, sha256)` pairs: macOS arm, Linux arm, and Linux x86. Intel macOS
is intentionally not advertised because the release matrix has no Intel macOS
target yet.

## Why no Linux `install.sh` on macOS

`install.sh` exits with status `1` on macOS/Windows — Homebrew and winget are
the supported channels there, preserving their uninstall/update lifecycle.
