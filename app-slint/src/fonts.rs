//! 字体回退（#532）：让默认按文字显示的 emoji 也能落到彩色 emoji 字体。
//!
//! Parley 只给「按 emoji 显示」的字簇（`Emoji_Presentation=Yes` 或带 VS16）
//! 追加 emoji 字体；`👁`（U+1F441）、`☺`、`✌` 这类 `Emoji_Presentation=No`
//! 又没带 U+FE0F 的码位按文字处理，只查正文字体和按书写系统选的系统回退。
//! 它们的书写系统是 Common，会并进前后的汉字段，回退只拿到苹方之类的
//! 中文字体，没有字形就画成方块。Flutter（Skia）按字符本身问系统，会落到
//! Apple Color Emoji。
//!
//! 做法：把平台的 emoji 字体接在 `sans-serif` 通用族末尾。Slint 的 `Text`
//! 和评论排版（`reply_text.rs`）的字体列表都以 `system-ui, sans-serif` 结尾，
//! 正文字体有的字形照旧用正文字体，都没有时先试 emoji 字体，再走按书写
//! 系统的回退（中文仍由苹方等负责，emoji 字体没有汉字）。
//! 字体集合是 Slint 的共享集合，改一次全局生效，须在平台初始化之后调用。
//!
//! iOS 另有一步：注册自带的简体中文字体作为汉字回退（#206，见 `fonts_ios.rs`）。
//!
//! Android 另有一步（#448）：fontique 读 `/system/etc/fonts.xml` 时，为绕开
//! 「歧义汉字找不到字体」把不带语言的汉字（`Hani`）回退写死成了 `zh-Hant`
//! 那一档（Noto Sans CJK TC），于是界面上的中文全按繁体字形画，「骨」「直」
//! 「说」这类字看着像繁体或日文。改成简体那一面（SC）。
//!
//! 「系统给 `zh-Hans` 的那一档」本身也不可靠（#757 第 17 项）：fonts.xml 里
//! 简繁日韩四档都指向同一个 `NotoSansCJK-Regular.ttc`，靠 `index` 区分，
//! `postScriptName` 却一律写 `NotoSansCJKjp-Regular`；fontique 0.12 只按
//! `postScriptName` 找、不看 `index`，于是 `zh-Hans` 也落到日文那一面
//! （小米 Android 14 实测日志「汉字回退改用 Noto Sans CJK JP」）。ttc 的每一面
//! 扫描时都按真实族名注册过，所以先按族名找简体那一面，找不到才用那一档。

use slint::fontique_012::fontique::{self, GenericFamily};

#[cfg(target_os = "ios")]
#[path = "fonts_ios.rs"]
mod ios;

/// 把 emoji 字体接到 `sans-serif` 末尾；重复调用不会重复追加。
/// iOS 上先注册自带的中文字体。
pub fn install() {
    let mut collection = slint::fontique_012::shared_collection();
    #[cfg(target_os = "ios")]
    ios::install_han_fallback(&mut collection);
    #[cfg(target_os = "android")]
    prefer_simplified_han(&mut collection);
    append_emoji_to_sans_serif(&mut collection);
}

/// 简体汉字字体的族名，按优先顺序：AOSP 的 ttc 里简体那一面，及个别 ROM
/// 单独放的思源 / Noto 简体。
#[cfg(target_os = "android")]
const SIMPLIFIED_HAN_FAMILIES: [&str; 3] =
    ["Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC"];

#[cfg(target_os = "android")]
fn prefer_simplified_han(collection: &mut fontique::Collection) {
    use fontique::{FallbackKey, Script};
    let by_name = SIMPLIFIED_HAN_FAMILIES
        .into_iter()
        .find_map(|name| collection.family_id(name));
    let family = by_name.or_else(|| {
        ["zh-Hans", "zh-CN"].into_iter().find_map(|locale| {
            collection
                .fallback_families(FallbackKey::from((Script::from_bytes(*b"Hani"), locale)))
                .next()
        })
    });
    let Some(family) = family else {
        eprintln!("[fonts] 系统里没找到 zh-Hans 的汉字字体，中文按 fontique 默认回退");
        return;
    };
    eprintln!(
        "[fonts] 汉字回退改用 {}",
        collection.family_name(family).unwrap_or("?")
    );
    // 繁体语境（zh-Hant / zh-TW / zh-HK）与日文的回退不动。
    for script in [*b"Hani", *b"Bopo"] {
        let script = Script::from_bytes(script);
        collection.set_fallbacks(FallbackKey::new(script, None), std::iter::once(family));
        for locale in ["zh", "zh-Hans", "zh-CN"] {
            collection.set_fallbacks(FallbackKey::from((script, locale)), std::iter::once(family));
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
