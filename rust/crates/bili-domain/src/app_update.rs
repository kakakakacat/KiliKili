//! 检查更新的规则（#611）。
//!
//! 基线在 `v0.1.0:lib/utils/update.dart`：取 GitHub 的 release 列表，拿第一条的
//! `created_at` 与本包的构建时间比，新了就弹框，按平台给几个下载按钮，点了
//! 按平台 / ABI 从附件里挑安装包。请求与解析在 `bili_api::app_update`；
//! 这里是「算不算新版本」「给哪些按钮」「挑哪个包」三条规则。
//!
//! Slint 安装包的命名还没定（#450），挑包规则只认「名字里含平台标记、以扩展名
//! 结尾」，平台标记由宿主传入，命名定了改宿主那一个参数即可。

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

/// 挑包时在附件名里找的平台标记：Android 是首选 ABI（`supportedAbis.first`，
/// 如 `arm64-v8a`），其余平台是系统名。Android 拿不到 ABI 时退回系统名。
#[must_use]
pub fn platform_token<'a>(os: &'a str, android_abis: &'a [String]) -> &'a str {
    if os == "android" {
        android_abis.first().map_or(os, String::as_str)
    } else {
        os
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

/// 按平台标记与扩展名挑安装包：第一个名字里含 `token`、且（扩展名为空或）
/// 以扩展名结尾的附件。
#[must_use]
pub fn download_target(assets: &[ReleaseAsset], token: &str, ext: Option<&str>) -> DownloadTarget {
    if assets.is_empty() {
        return DownloadTarget::Nothing;
    }
    assets
        .iter()
        .find(|a| a.name.contains(token) && ext.is_none_or(|e| e.is_empty() || a.name.ends_with(e)))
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

    #[test]
    fn android_uses_the_first_abi() {
        let abis = vec!["arm64-v8a".to_owned(), "armeabi-v7a".to_owned()];
        assert_eq!(platform_token("android", &abis), "arm64-v8a");
        assert_eq!(platform_token("android", &[]), "android");
        assert_eq!(platform_token("windows", &abis), "windows");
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
        assert_eq!(
            download_target(&r.assets, "windows", Some("exe")),
            DownloadTarget::Asset("https://dl/KiliKili_windows_0.1.0.exe".into())
        );
        assert_eq!(
            download_target(&r.assets, "arm64-v8a", None),
            DownloadTarget::Asset("https://dl/KiliKili_android_0.1.0_arm64-v8a.apk".into())
        );
        assert_eq!(
            download_target(&r.assets, "windows", Some("")),
            DownloadTarget::Asset("https://dl/KiliKili_windows_0.1.0.zip".into())
        );
        assert_eq!(
            download_target(&r.assets, "macos", None),
            DownloadTarget::LatestPage
        );
        assert_eq!(download_target(&[], "macos", None), DownloadTarget::Nothing);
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
