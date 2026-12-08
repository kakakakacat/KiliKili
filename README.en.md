<div align="center">
    <h1>KiliKili</h1>

[中文](README.md) | English

<p>A third-party BiliBili client with a Rust core and a Slint UI</p>

<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-android-home.png" width="24%" alt="Android home" />
<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-android-video.png" width="24%" alt="Android video" />
<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-ios-home.png" width="24%" alt="iOS home" />
<img src="https://raw.githubusercontent.com/kakakakacat/KiliKili/v0.1.0/assets/screenshots/kilikili-ios-video.png" width="24%" alt="iOS video" />

</div>

<br/>

## Platforms

| Platform | Minimum OS |
| --- | --- |
| Android | 7.0 (API 24) |
| iOS / iPadOS | 15.0 |
| macOS | 12 Monterey |
| Windows | 10 (64-bit) |
| Linux | glibc 2.38+ (experimental, never run on real hardware) |

Every build except Android is unsigned, so you have to get past the OS warning first;
the steps are on the [release page](https://github.com/kakakakacat/KiliKili/releases/latest).

## Highlights

| | |
| --- | --- |
| **Rust core** | Faster |
| **GPU interpolation** | 24/30 fps up to 60, even on low-end devices ([measured](docs/m0/spikes/2026-11-24-interp-218.md)) |
| **Liquid Glass droplet** | Bottom-bar indicator stretches and springs back |
| **Rebuilt "Mine" page** | Account card + a single tool capsule |
| **Nothing extra** | No ads, no splash, no shop, no push SDK |

## Coming next

| | |
| --- | --- |
| GPU frame interpolation | [#211](https://github.com/kakakakacat/KiliKili/issues/211) |
| Search inside a video | [#213](https://github.com/kakakakacat/KiliKili/issues/213) |
| Smarter danmaku | [#214](https://github.com/kakakakacat/KiliKili/issues/214) |
| Liquid Glass everywhere | [#224](https://github.com/kakakakacat/KiliKili/issues/224) |
| Flexible playback speed | [#291](https://github.com/kakakakacat/KiliKili/issues/291) |
| Animated avatars | [#292](https://github.com/kakakakacat/KiliKili/issues/292) |
| Fancy skins | [#316](https://github.com/kakakakacat/KiliKili/issues/316) |

## Download

[Latest release](https://github.com/kakakakacat/KiliKili/releases/latest) · [All releases](https://github.com/kakakakacat/KiliKili/releases) · [Feedback](https://github.com/kakakakacat/KiliKili/issues)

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
