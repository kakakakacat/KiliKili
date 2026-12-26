<div align="center">
    <h1>KiliKili</h1>

[中文](README.md) | English

<p>A third-party BiliBili client with a Rust core and a Slint UI</p>

<img src="assets/screenshots/kilikili-macos-home.png" width="49%" alt="macOS home" />
<img src="assets/screenshots/kilikili-macos-video.png" width="49%" alt="macOS player" />
<br/>
<img src="assets/screenshots/kilikili-ios-home.png" width="24%" alt="iOS home" />
<img src="assets/screenshots/kilikili-ios-video.png" width="24%" alt="iOS player" />
<p><sub>Screenshots from an earlier version show the home and player screens on macOS and iOS.</sub></p>

</div>

<br/>

## Platforms

| Platform | Minimum OS | Architecture |
| --- | --- | --- |
| Android | 7.0 (API 24) | arm64-v8a |
| iOS / iPadOS | 16.0 | arm64 |
| macOS | 11 Big Sur | Apple silicon / Intel |
| Windows | 10 (64-bit) | x64 |
| Linux | glibc 2.39+ (experimental, not tested on real hardware) | x86_64 |

Only 64-bit builds are provided. There are no packages for 32-bit systems or 32-bit Android devices (armeabi-v7a).

Every build except Android is unsigned, so you have to get past the OS warning first;
see [Installing](#installing) below.

## Highlights

| | |
| --- | --- |
| **Rust core + Slint UI** | All five platforms share the same Rust application core and use Slint for the interface |
| **Refreshed UI** | Redesigned home, player, search, favorites, and activity subpages |
| **GPU interpolation** | 24/30 fps videos can follow the display refresh rate and fall back to the source frame rate under load ([measured](docs/m0/spikes/2026-11-24-interp-218.md)) |
| **Liquid Glass droplet** | Bottom-bar indicator stretches and springs back |
| **Flexible speed** | Custom playback speed presets |
| **Rebuilt "Mine" page** | Account card + a single tool capsule |
| **Nothing extra** | No ads, no shop, no push SDK |

## What’s new in 0.3.0

- Refreshed search, favorites, and activity subpages, plus a new particle transition for the home carousel.
- Dedicated playback pages for series, films, and courses, plus resume and watch-progress sync for regular online videos.
- Official live captions on streams that carry them. On phones, swipe vertically on the left for brightness or on the right for volume.

See the [0.3.0 release notes](docs/release/RELEASE-NOTES-0.3.0.md) for new features, bug fixes, and installation details.
[0.3.1](docs/release/RELEASE-NOTES-0.3.1.md) fixes the 0.3.0 build lockfiles without adding app features.
The v0.3.1 tag points to `2f3eaed`; the two macOS DMGs added later to [that release](https://github.com/kakakakacat/KiliKili/releases/tag/v0.3.1) were built from `319e0e6`, not from the tag.

## UI changes on `main` (unreleased)

These redesigns have merged into `main` and are not included in the v0.3.1 packages:

- [Offline cache and downloads](https://github.com/kakakakacat/KiliKili/issues/987) and [player overlays](https://github.com/kakakakacat/KiliKili/issues/988).
- [Creator profiles and following](https://github.com/kakakakacat/KiliKili/issues/989), [accounts and security](https://github.com/kakakakacat/KiliKili/issues/990), and [Discover subpages](https://github.com/kakakakacat/KiliKili/issues/991).
- [Audio and music](https://github.com/kakakakacat/KiliKili/issues/992), plus [shared overlays and common UI states](https://github.com/kakakakacat/KiliKili/issues/993).

Build commit [`ea7e19e5816e`](https://github.com/kakakakacat/KiliKili/commit/ea7e19e5816e7f47beec5f3d41706ae028d6f87a) to try these changes.
[Regression CI](https://github.com/kakakakacat/KiliKili/actions/runs/50294676652) passed for that commit; it neither produces packages nor replaces testing on real devices.
To make a test package, pick the target platforms as described in [Manual builds](docs/ci/OPERATIONS.md#手动构建) and leave `tag` blank so no Release is created.

## Coming next

| | |
| --- | --- |
| Search inside a video | [#213](https://github.com/kakakakacat/KiliKili/issues/213) |
| Smarter danmaku | [#214](https://github.com/kakakakacat/KiliKili/issues/214) |
| Expanded Liquid Glass components | [#224](https://github.com/kakakakacat/KiliKili/issues/224) |
| Fancy skins | [#316](https://github.com/kakakakacat/KiliKili/issues/316) |

## Download

[Latest release](https://github.com/kakakakacat/KiliKili/releases/latest) · [All releases](https://github.com/kakakakacat/KiliKili/releases) · [Feedback](https://github.com/kakakakacat/KiliKili/issues)

## Installing

Packages are on the [release page](https://github.com/kakakakacat/KiliKili/releases/latest); download them only from there.
Everything except Android is unsigned, so the OS will warn you. That is expected; the steps below get past it.
Replace `<version>` in the file names with the actual version.

**Android** — install `KiliKili_android_<version>_arm64-v8a.apk`. If installing unknown apps is blocked,
allow the source when prompted; if Play Protect says "unknown developer", tap "More details → Install anyway".
New versions install over the old one.

**iOS / iPadOS** — the `.ipa` is unsigned. Sign and install it with your own Apple ID using
[AltStore](https://altstore.io/), [SideStore](https://sidestore.io/) or [Sideloadly](https://sideloadly.io/).
Then trust the developer under Settings → General → VPN & Device Management, and turn on
Settings → Privacy & Security → Developer Mode. Apps signed with a free Apple ID expire after 7 days; re-sign with the same tool.

In AltStore Classic or SideStore, open Sources, tap + and paste this URL.
Refresh the source to see new releases. Free Apple IDs still require renewal every 7 days.

`https://raw.githubusercontent.com/kakakakacat/KiliKili/altsource/apps.json`

**macOS** — pick the package for your chip: `KiliKili_mac_<version>_arm64.dmg` for Apple silicon (M1, M2, …),
`KiliKili_mac_<version>_x86_64.dmg` for Intel. Not sure which you have? Open the Apple menu → About This Mac: a
"Chip" line reading Apple M… means Apple silicon, a "Processor" line reading Intel means Intel. The Intel package also
runs on Apple silicon through Rosetta, but slower; the Apple silicon package will not open on an Intel Mac.
Open the dmg and drag KiliKili into Applications. If the first launch says the developer
cannot be verified, click "Open Anyway" in System Settings → Privacy & Security; if it says the app is damaged, run:

```sh
xattr -dr com.apple.quarantine /Applications/KiliKili.app
```

**Windows** — run `KiliKili_windows_<version>_x64_setup.exe`; on the blue "Windows protected your PC" screen click
"More info → Run anyway". For the portable build, unzip `KiliKili_windows_<version>_x64_portable.zip` and run it.

**Linux (experimental, never tested on a real machine)** — pick one:

```sh
sudo apt install ./KiliKili_linux_<version>_amd64.deb   # Debian / Ubuntu
sudo dnf install ./KiliKili_linux_<version>_amd64.rpm   # Fedora and friends
chmod +x KiliKili_linux_<version>_amd64.AppImage && ./KiliKili_linux_<version>_amd64.AppImage
```

The `.tar.gz` is a ready-to-run directory.

## Building from source

The UI is [Slint](https://slint.dev); the host app lives in [`app-slint/`](app-slint) and the
business core in the [`rust/`](rust) workspace. The Flutter app (0.1.0 and earlier) has been
removed from the repository (#454); its source is only in tag
[`v0.1.0`](https://github.com/kakakakacat/KiliKili/tree/v0.1.0).

- Desktop (macOS / Windows / Linux): `cd app-slint && cargo run --release`. Playback needs
  libmpv, looked up at runtime via `KILIKILI_MPV_LIB`, then the platform's default library name.
- Android: `app-slint/android-build.sh` (Android SDK, NDK and JDK 17+; see the script header).
- iOS: macOS only, with `app-slint/ios-build.sh`.

Release packages for every platform are built by GitHub Actions; signing is described in
[docs/release/SIGNING.md](docs/release/SIGNING.md).

## Thanks

Based on [PiliPlus](https://github.com/bggRGjQaUbCoE/PiliPlus); thanks to [PiliPalaX](https://github.com/orz12/PiliPalaX), [PiliPala](https://github.com/guozhigq/pilipala) and all contributors. Unofficial client, released under [GPL-3.0](LICENSE).
