//! 检查更新的规则（#611）。
//!
//! 基线在 `v0.1.0:lib/utils/update.dart`：取 GitHub 的 release 列表，拿第一条的
//! `created_at` 与本包的构建时间比，新了就弹框，按平台给几个下载按钮，点了
//! 按平台 / ABI 从附件里挑安装包。请求与解析在 `bili_api::app_update`；
//! 这里是「算不算新版本」「给哪些按钮」「挑哪个包」三条规则。
//!
//! 挑包规则只认「名字里含全部平台标记、以扩展名结尾」。平台标记由宿主给的
//! 系统名 / CPU 架构 / Android ABI 换算（[`platform_tokens`]），与各平台
//! workflow 产出的附件名对应；改附件命名时两边一起改。

use serde::Serialize;

use crate::search_filter::days_from_civil;

/// 仓库地址（基线 `Constants.sourceCodeUrl`）。
pub const SOURCE_CODE_URL: &str = "https://github.com/kakakakacat/KiliKili";

/// release 列表接口（基线 `Api.latestApp`）。
pub const RELEASES_API: &str = "https://api.github.com/repos/kakakakacat/KiliKili/releases";

/// 挑不到安装包时打开的页面（基线 `onDownload` 的 `catch` 分支）。
pub const LATEST_RELEASE_URL: &str = "https://github.com/kakakakacat/KiliKili/releases/latest";

/// 「点此查看完整更新(即commit)内容」打开的页面。
pub const COMMITS_URL: &str = "https://github.com/kakakakacat/KiliKili/commits/main";

/// 一个 release 附件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
}

/// 最新一条 release。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Release {
    pub tag_name: String,
    pub body: String,
    /// `created_at`，Unix 秒。
    pub created_at: i64,
    pub assets: Vec<ReleaseAsset>,
}

/// 一次检查的结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateCheck {
    /// 接口回的不是列表或是空列表（多为 GitHub 限流回的错误对象）。基线
    /// 只在手动检查时提示「检查更新失败，GitHub接口未返回数据，请检查网络」。
    NoData,
    /// 本包不比最新 release 旧。基线只在手动检查时提示「已是最新版本」。
    UpToDate,
    /// 有新版本，弹框。
    Available(Release),
}

/// 有没有新版本：本包构建时间（Unix 秒）**小于** release 的 `created_at` 才算。
///
/// 基线 `BuildConfig.buildTime >= latest` 判为最新；构建时间没注入时是 0，
/// 于是任何 release 都算新版本——宿主自己的「调试构建不检查」挡掉这种情况。
#[must_use]
pub fn judge(build_time: i64, latest: Option<Release>) -> UpdateCheck {
    match latest {
        None => UpdateCheck::NoData,
        Some(r) if build_time >= r.created_at => UpdateCheck::UpToDate,
        Some(r) => UpdateCheck::Available(r),
    }
}

/// 弹框里的一个下载按钮：按钮字与要挑的扩展名（`None` 不限）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DownloadChoice {
    pub label: &'static str,
    pub ext: Option<&'static str>,
}

/// 按宿主平台给下载按钮（`os` 取基线 `Platform.operatingSystem` 的写法，与
/// Rust `std::env::consts::OS` 一致：`windows` / `linux` / `macos` / `android` / `ios`）。
#[must_use]
pub fn download_choices(os: &str) -> &'static [DownloadChoice] {
    const fn c(label: &'static str, ext: Option<&'static str>) -> DownloadChoice {
        DownloadChoice { label, ext }
    }
    const WINDOWS: &[DownloadChoice] = &[c("zip", Some("zip")), c("exe", Some("exe"))];
    const LINUX: &[DownloadChoice] = &[
        c("rpm", Some("rpm")),
        c("deb", Some("deb")),
        c("targz", Some("tar.gz")),
    ];
    const OTHER: &[DownloadChoice] = &[c("Github", None)];
    match os {
        "windows" => WINDOWS,
        "linux" => LINUX,
        _ => OTHER,
    }
}

/// 挑包时附件名里必须**同时**含有的标记。
///
/// - Android：首选 ABI（`supportedAbis.first`，如 `arm64-v8a`），拿不到时退回系统名。
/// - macOS（#967）：按芯片拆成两个包，`KiliKili_mac_<版本>_arm64.dmg` 与
///   `KiliKili_mac_<版本>_x86_64.dmg`（`mac.yml`），所以要同时对上 `_mac_` 与架构后缀。
///   `arch` 取 Rust `std::env::consts::ARCH` 的写法（`aarch64` / `x86_64`）；
///   `rosetta` 为真表示这是 Intel 版跑在 M 系列芯片上（Rosetta 转译），此时推荐
///   arm64 包——原生跑更快，而且用户多半是当初下错了包。认不出的架构照样拼成
///   标记，对不上任何附件，落到打开 Release 页，由用户自己选。
///
///   刻意不再认旧的 `macos` 标记：旧的通用包（`KiliKili_macos_<版本>.dmg`）只出现在
///   比本版更早的 release 里，而只有更新的 release 才会走到挑包这一步。
/// - 其余平台：系统名。
#[must_use]
pub fn platform_tokens(
    os: &str,
    arch: &str,
    rosetta: bool,
    android_abis: &[String],
) -> Vec<String> {
    match os {
        "android" => vec![android_abis.first().map_or(os, String::as_str).to_owned()],
        "macos" => {
            let chip = match arch {
                "aarch64" => "arm64",
                "x86_64" if rosetta => "arm64",
                other => other,
            };
            vec!["_mac_".to_owned(), format!("_{chip}.")]
        }
        _ => vec![os.to_owned()],
    }
}

/// 点了下载按钮之后打开哪里。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadTarget {
    /// 挑中的安装包。
    Asset(String),
    /// 有附件但没有一个对得上：打开 [`LATEST_RELEASE_URL`]。
    LatestPage,
    /// release 没有附件：基线什么也不打开（`assets` 为空时 `download` 直接
    /// 返回、不抛错，也就走不到打开 releases 页的兜底）。照搬（#611）。
    Nothing,
}

/// 按平台标记与扩展名挑安装包：第一个名字里含全部 `tokens`、且（扩展名为空或）
/// 以扩展名结尾的附件。`tokens` 为空时不限平台（宿主不该这么传）。
#[must_use]
pub fn download_target(
    assets: &[ReleaseAsset],
    tokens: &[String],
    ext: Option<&str>,
) -> DownloadTarget {
    if assets.is_empty() {
        return DownloadTarget::Nothing;
    }
    assets
        .iter()
        .find(|a| {
            tokens.iter().all(|t| a.name.contains(t.as_str()))
                && ext.is_none_or(|e| e.is_empty() || a.name.ends_with(e))
        })
        .map_or(DownloadTarget::LatestPage, |a| {
            DownloadTarget::Asset(a.download_url.clone())
        })
}

/// 解析 GitHub 的时间（RFC 3339，如 `2026-12-01T08:30:00Z`）成 Unix 秒。
///
/// 基线用 `DateTime.parse`；GitHub 一律给 UTC 的 `Z`，这里也接受 `±hh:mm`
/// 偏移与小数秒（截掉），不带时区的按 UTC 算（基线会按本地时间，GitHub
/// 不会这么给）。认不出返回 `None`。
#[must_use]
pub fn parse_github_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (date, rest) = s.split_once(['T', 't', ' '])?;
    let mut d = date.splitn(3, '-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: i64 = d.next()?.parse().ok()?;
    let da: i64 = d.next()?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) {
        return None;
    }

    let (time, offset) = if let Some(t) = rest.strip_suffix(['Z', 'z']) {
        (t, 0)
    } else if let Some(i) = rest.rfind(['+', '-']) {
        let (t, off) = rest.split_at(i);
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let (oh, om) = off[1..].split_once(':').unwrap_or((&off[1..], "0"));
        let oh: i64 = oh.parse().ok()?;
        let om: i64 = om.parse().ok()?;
        (t, sign * (oh * 3600 + om * 60))
    } else {
        (rest, 0)
    };
    let time = time.split_once('.').map_or(time, |(t, _)| t);
    let mut t = time.splitn(3, ':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next()?.parse().ok()?;
    let se: i64 = t.next().map_or(Some(0), |v| v.parse().ok())?;
    if h > 23 || mi > 59 || se > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + se - offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(created_at: i64, assets: &[&str]) -> Release {
        Release {
            tag_name: "v0.1.0".into(),
            body: String::new(),
            created_at,
            assets: assets
                .iter()
                .map(|n| ReleaseAsset {
                    name: (*n).to_owned(),
                    download_url: format!("https://dl/{n}"),
                })
                .collect(),
        }
    }

    #[test]
    fn newer_only_when_build_time_is_strictly_older() {
        assert_eq!(judge(100, None), UpdateCheck::NoData);
        assert_eq!(judge(100, Some(release(100, &[]))), UpdateCheck::UpToDate);
        assert_eq!(judge(101, Some(release(100, &[]))), UpdateCheck::UpToDate);
        assert!(matches!(
            judge(99, Some(release(100, &[]))),
            UpdateCheck::Available(_)
        ));
    }

    #[test]
    fn buttons_per_platform() {
        let labels = |os| {
            download_choices(os)
                .iter()
                .map(|c| (c.label, c.ext))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels("windows"),
            [("zip", Some("zip")), ("exe", Some("exe"))]
        );
        assert_eq!(
            labels("linux"),
            [
                ("rpm", Some("rpm")),
                ("deb", Some("deb")),
                ("targz", Some("tar.gz"))
            ]
        );
        assert_eq!(labels("macos"), [("Github", None)]);
        assert_eq!(labels("android"), [("Github", None)]);
    }

    fn tokens(os: &str, arch: &str, rosetta: bool, abis: &[String]) -> Vec<String> {
        platform_tokens(os, arch, rosetta, abis)
    }

    #[test]
    fn android_uses_the_first_abi() {
        let abis = vec!["arm64-v8a".to_owned(), "armeabi-v7a".to_owned()];
        assert_eq!(tokens("android", "aarch64", false, &abis), ["arm64-v8a"]);
        assert_eq!(tokens("android", "aarch64", false, &[]), ["android"]);
        assert_eq!(tokens("windows", "x86_64", false, &abis), ["windows"]);
        assert_eq!(tokens("linux", "x86_64", false, &[]), ["linux"]);
    }

    #[test]
    fn picks_by_token_and_extension() {
        let r = release(
            0,
            &[
                "KiliKili_windows_0.1.0.zip",
                "KiliKili_windows_0.1.0.exe",
                "KiliKili_android_0.1.0_arm64-v8a.apk",
                "KiliKili_linux_0.1.0.tar.gz",
            ],
        );
        let t = |os, arch| tokens(os, arch, false, &[]);
        assert_eq!(
            download_target(&r.assets, &t("windows", "x86_64"), Some("exe")),
            DownloadTarget::Asset("https://dl/KiliKili_windows_0.1.0.exe".into())
        );
        assert_eq!(
            download_target(&r.assets, &["arm64-v8a".to_owned()], None),
            DownloadTarget::Asset("https://dl/KiliKili_android_0.1.0_arm64-v8a.apk".into())
        );
        assert_eq!(
            download_target(&r.assets, &t("windows", "x86_64"), Some("")),
            DownloadTarget::Asset("https://dl/KiliKili_windows_0.1.0.zip".into())
        );
        assert_eq!(
            download_target(&r.assets, &t("macos", "aarch64"), None),
            DownloadTarget::LatestPage
        );
        assert_eq!(
            download_target(&[], &t("macos", "aarch64"), None),
            DownloadTarget::Nothing
        );
    }

    /// #967：macOS 按芯片拆成两个包，按架构挑；对不上就打开 Release 页。
    #[test]
    fn macos_picks_by_chip() {
        let r = release(
            0,
            &[
                // Android 的 arm64 包排在前面，不能被 macOS 的 arm64 误挑中。
                "KiliKili_android_0.2.2_arm64-v8a.apk",
                "KiliKili_mac_0.2.2_arm64.dmg",
                "KiliKili_mac_0.2.2_x86_64.dmg",
                "KiliKili_linux_0.2.2_x86_64.AppImage",
            ],
        );
        let pick =
            |arch, rosetta| download_target(&r.assets, &tokens("macos", arch, rosetta, &[]), None);

        assert_eq!(
            pick("aarch64", false),
            DownloadTarget::Asset("https://dl/KiliKili_mac_0.2.2_arm64.dmg".into())
        );
        assert_eq!(
            pick("x86_64", false),
            DownloadTarget::Asset("https://dl/KiliKili_mac_0.2.2_x86_64.dmg".into())
        );
        // Intel 版经 Rosetta 跑在 M 系列上：推荐原生的 arm64 包。
        assert_eq!(
            pick("x86_64", true),
            DownloadTarget::Asset("https://dl/KiliKili_mac_0.2.2_arm64.dmg".into())
        );
        // 认不出的架构：不猜，打开 Release 页。
        assert_eq!(pick("powerpc", false), DownloadTarget::LatestPage);
    }

    #[test]
    fn macos_without_matching_chip_opens_release_page() {
        // 只有一种芯片的包，或只有旧的通用包：都打开 Release 页。
        let only_arm = release(0, &["KiliKili_mac_0.2.2_arm64.dmg"]);
        assert_eq!(
            download_target(
                &only_arm.assets,
                &tokens("macos", "x86_64", false, &[]),
                None
            ),
            DownloadTarget::LatestPage
        );
        let universal = release(0, &["KiliKili_macos_0.2.0.dmg"]);
        assert_eq!(
            download_target(
                &universal.assets,
                &tokens("macos", "aarch64", false, &[]),
                None
            ),
            DownloadTarget::LatestPage
        );
    }

    #[test]
    fn github_time() {
        assert_eq!(parse_github_time("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_github_time("2026-12-01T08:30:00Z"),
            Some(1_796_113_800)
        );
        assert_eq!(
            parse_github_time("2026-12-01T16:30:00.123+08:00"),
            Some(1_796_113_800)
        );
        assert_eq!(parse_github_time("garbage"), None);
        assert_eq!(parse_github_time("2026-13-01T00:00:00Z"), None);
    }
}
