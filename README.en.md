<div align="center">
    <h1>KiliKili</h1>

[中文](README.md) | English

<p>A third-party BiliBili client with a Rust core and a Slint UI</p>

<img src="assets/screenshots/kilikili-macos-home.png" width="49%" alt="macOS home" />
<img src="assets/screenshots/kilikili-macos-video.png" width="49%" alt="macOS player" />
<br/>
<img src="assets/screenshots/kilikili-ios-home.png" width="24%" alt="iOS home" />
<img src="assets/screenshots/kilikili-ios-video.png" width="24%" alt="iOS player" />

</div>

<br/>

## Platforms

| Platform | Minimum OS |
| --- | --- |
| Android | 7.0 (API 24) |
| iOS / iPadOS | 16.0 |
| macOS | 11 Big Sur |
| Windows | 10 (64-bit) |
| Linux | glibc 2.39+ (experimental, never run on real hardware) |

Every build except Android is unsigned, so you have to get past the OS warning first;
see [Installing](#installing) below.

## Highlights

| | |
| --- | --- |
| **Goodbye, Flutter** | Rebuilt on Slint + Rust, a modern cross-platform stack; faster and lighter on memory with every release |
| **Refreshed UI** | Home and video playback pages are redesigned; other pages are being brought over step by step |
| **GPU interpolation** | Frame interpolation follows the display refresh rate and falls back to the source frame rate under load ([measured](docs/m0/spikes/2026-11-24-interp-218.md)) |
| **Liquid Glass droplet** | Bottom-bar indicator stretches and springs back |
| **Flexible speed** | Custom playback speed presets |
| **Rebuilt "Mine" page** | Account card + a single tool capsule |
| **Nothing extra** | No ads, no shop, no push SDK |

## What’s new in 0.3.0

- Refreshed search, favorites, and activity subpages, plus a new particle transition for the home carousel.
- Dedicated playback pages for series, films, and courses, plus resume and watch-progress sync for regular online videos.
- Official live captions on streams that carry them. On touch devices, swipe vertically on the left for brightness or on the right for volume.

See the [0.3.0 release notes](docs/release/RELEASE-NOTES-0.3.0.md) for new features, bug fixes, and installation details.
[0.3.1](docs/release/RELEASE-NOTES-0.3.1.md) fixes the 0.3.0 build lockfiles without adding app features.

## Coming next

| | |
| --- | --- |
| Search inside a video | [#213](https://github.com/kakakakacat/KiliKili/issues/213) |
| Smarter danmaku | [#214](https://github.com/kakakakacat/KiliKili/issues/214) |
| Liquid Glass everywhere | [#224](https://github.com/kakakakacat/KiliKili/issues/224) |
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
