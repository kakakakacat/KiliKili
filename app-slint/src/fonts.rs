//! 字体回退（#532）：让默认按文字显示的 emoji 也能落到彩色 emoji 字体。
//!
//! Parley 只给「按 emoji 显示」的字簇（`Emoji_Presentation=Yes` 或带 VS16）
//! 追加 emoji 字体；`👁`（U+1F441）、`☺`、`✌` 这类 `Emoji_Presentation=No`
//! 又没带 U+FE0F 的码位按文字处理，只查正文字体和按书写系统选的系统回退。
//! 它们的书写系统是 Common，会并进前后的汉字段，回退只拿到苹方之类的
//! 中文字体，没有字形就画成方块。基线（Skia）按字符本身问系统，会落到
//! Apple Color Emoji。
//!
//! 做法：把平台的 emoji 字体接在 `sans-serif` 通用族末尾。Slint 的 `Text`
//! 和评论排版（`reply_text.rs`）的字体列表都以 `system-ui, sans-serif` 结尾，
//! 正文字体有的字形照旧用正文字体，都没有时先试 emoji 字体，再走按书写
//! 系统的回退（中文仍由苹方等负责，emoji 字体没有汉字）。
//! 字体集合是 Slint 的共享集合，改一次全局生效，须在平台初始化之后调用。
//!
//! 汉字回退（#764）：Slint 不走平台原生的文字栈，由 fontique 自己读系统字体、
//! 按书写系统挑回退。界面语言固定简体中文（同基线），所以各平台都要让汉字
//! （`Hani`）与注音（`Bopo`）落到系统给简体中文的那个字体，否则同一个汉字可能
//! 按日文 / 繁体字形画：
//!
//! - Windows / macOS / Linux：按 `zh-CN` 问 fontique 的系统后端（DirectWrite 的
//!   系统回退、CoreText、fontconfig），把结果设为不带语言与中文语言的回退。
//!   不带语言时它们按系统语言或默认顺序决定，非中文系统上常落到日文字体。
//!   macOS 的苹方只有 hvgl 轮廓画不了，fontique 自己退到「Heiti SC」。
//! - Android：fontique 解析 `fonts.xml` 只认 `postScriptName`、不看 ttc 的
//!   `index`，而简繁日韩四档都写成 `NotoSansCJKjp-Regular`，`zh-Hans` 会落到
//!   日文那一面（#757 第 17 项，小米 Android 14 实测）。所以直接问系统
//!   （`fonts_android.rs`，NDK `AFontMatcher`），拿到的就是原生应用用的字体
//!   （小米上是 MiSans）；API < 29 或问不到时按族名找 `Noto Sans CJK SC`。
//!
//! 回退不只放这一个字体（#930）：后面接着 Noto Sans CJK SC 等能画全 CJK 的字体
//! 和原来的系统回退，首选字体缺字（厂商字体常没有繁体字）时接着往下退。
//! - iOS：苹方画不了、系统里能画的只有日文的冬青黑体，自带 Noto Sans SC
//!   （#206，`fonts_ios.rs`）。
//!
//! 繁体与日文语境（`zh-Hant`、`ja` 等带语言的键）的回退不动。

use slint::fontique_012::fontique::{self, GenericFamily};
#[cfg(not(target_os = "ios"))]
use slint::fontique_012::fontique::{FallbackKey, FamilyId, Script};

#[cfg(target_os = "ios")]
#[path = "fonts_ios.rs"]
mod ios;

#[cfg(target_os = "android")]
#[path = "fonts_android.rs"]
mod android;

/// 改写哪几个键：不带语言的，加上常见的简体与笼统中文标签。
#[cfg(not(target_os = "ios"))]
const HAN_SCRIPTS: [[u8; 4]; 2] = [*b"Hani", *b"Bopo"];
#[cfg(not(target_os = "ios"))]
const HAN_LOCALES: [&str; 3] = ["zh", "zh-Hans", "zh-CN"];

/// 先定汉字回退，再把 emoji 字体接到 `sans-serif` 末尾；重复调用不会重复追加。
pub fn install() {
    let mut collection = slint::fontique_012::shared_collection();
    #[cfg(target_os = "ios")]
    {
        ios::install_han_fallback(&mut collection);
        ios::remove_legacy_subtitle_fonts();
    }
    #[cfg(not(target_os = "ios"))]
    install_han_fallback(&mut collection);
    append_emoji_to_sans_serif(&mut collection);
}

#[cfg(not(target_os = "ios"))]
fn install_han_fallback(collection: &mut fontique::Collection) {
    let Some(family) = simplified_han_family(collection) else {
        eprintln!("[fonts] 没找到简体中文字体，汉字按 fontique 默认回退");
        return;
    };
    let chain = han_fallback_chain(collection, family);
    let names: Vec<_> = chain
        .iter()
        .map(|&id| collection.family_name(id).unwrap_or("?").to_owned())
        .collect();
    eprintln!("[fonts] 汉字回退改用 {}", names.join(" → "));
    set_han_fallback(collection, &chain);
}

/// 汉字回退链（#930）：首选系统简体字体，后面接着能画全 CJK 的字体，再接
/// fontique 原来按 `zh-CN` 给的回退。厂商字体（DN-ENG81 的阿里妈妈方圆体）
/// 往往只覆盖简体常用字，只放它一个时繁体字（「資產」）没处可退、画成方框。
#[cfg(not(target_os = "ios"))]
fn han_fallback_chain(collection: &mut fontique::Collection, first: FamilyId) -> Vec<FamilyId> {
    let mut chain = vec![first];
    let mut push = |id: FamilyId| {
        if !chain.contains(&id) {
            chain.push(id);
        }
    };
    for name in ["Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC"] {
        if let Some(id) = collection.family_id(name) {
            push(id);
        }
    }
    let previous: Vec<_> = collection
        .fallback_families(FallbackKey::from((Script::from_bytes(*b"Hani"), "zh-CN")))
        .collect();
    for id in previous {
        push(id);
    }
    chain
}

/// 系统给简体中文的那个字体。
#[cfg(target_os = "android")]
fn simplified_han_family(collection: &mut fontique::Collection) -> Option<FamilyId> {
    android::system_han_family(collection).or_else(|| {
        // API < 29 没有 `AFontMatcher`：AOSP 的 ttc 里简体那一面按真实族名注册过；
        // 个别 ROM 单独放思源 / Noto 简体。
        ["Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC"]
            .into_iter()
            .find_map(|name| collection.family_id(name))
    })
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
fn simplified_han_family(collection: &mut fontique::Collection) -> Option<FamilyId> {
    collection
        .fallback_families(FallbackKey::from((Script::from_bytes(*b"Hani"), "zh-CN")))
        .next()
}

#[cfg(not(target_os = "ios"))]
fn set_han_fallback(collection: &mut fontique::Collection, chain: &[FamilyId]) {
    for script in HAN_SCRIPTS {
        let script = Script::from_bytes(script);
        collection.set_fallbacks(FallbackKey::new(script, None), chain.iter().copied());
        for locale in HAN_LOCALES {
            collection.set_fallbacks(FallbackKey::from((script, locale)), chain.iter().copied());
        }
    }
}

pub fn append_emoji_to_sans_serif(collection: &mut fontique::Collection) {
    let emoji: Vec<_> = collection.generic_families(GenericFamily::Emoji).collect();
    let mut sans: Vec<_> = collection
        .generic_families(GenericFamily::SansSerif)
        .collect();
    let before = sans.len();
    for id in emoji {
        if !sans.contains(&id) {
            sans.push(id);
        }
    }
    if sans.len() != before {
        // 通用族是「自设的在前、系统的在后」；整组写回，emoji 才排在系统的
        // sans-serif（如 Helvetica）之后。
        collection.set_generic_families(GenericFamily::SansSerif, sans.into_iter());
    }
}
