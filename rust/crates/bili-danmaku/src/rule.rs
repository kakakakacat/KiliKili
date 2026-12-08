//! 弹幕屏蔽规则：关键词、正则、UID。
//!
//! 基线实现是 `v0.1.0:lib/models/user/danmaku_rule.dart` 的 `RuleFilter.remove`：
//! UID 命中、关键词子串命中、正则命中，三者任一即移除。
//!
//! 关键词与 UID 是精确可移植的（子串包含、集合命中）。**正则不是**：
//! 基线用 `RegExp`（ECMAScript 语法，UTF-16 码元语义），Rust 用
//! `regex`（无回溯，Unicode 码点语义）。两者的交集很大，但不是全集，
//! 而差集里的行为是**静默**的——同一条弹幕一边过滤了、一边没过滤，
//! 用户看到的是「我明明拉黑了，它还在飘」。
//!
//! 因此本模块的原则是：**只接受两端语义相同的子集，其余一律拒绝**
//! （issue #42、ADR-010）。迁移期拒绝后整条路径降级回基线，所以
//! 拒绝是安全的；现在没有基线可退，宿主走 [`FilterRules::from_user_rules`]
//! 逐条放弃，并把条数告诉用户。
//!
//! 判定本身已移到 [`bili_domain::regex_compat`]：推荐/分区屏蔽词（S3）
//! 是同一类用户正则，「哪些构造算分歧」只能有一处定义。本模块对外仍
//! 重新导出 [`divergent_construct`]，调用点与测试不必跟着改。

use std::collections::HashSet;

use bili_domain::danmaku::DanmakuElem;
use bili_domain::error::DomainError;
use bili_domain::regex_compat::compile_user_pattern;
pub use bili_domain::regex_compat::divergent_construct;
use regex::Regex;

/// 编译后的屏蔽规则。
#[derive(Debug, Clone, Default)]
pub struct FilterRules {
    keywords: Vec<String>,
    regexes: Vec<Regex>,
    uids: HashSet<String>,
}

impl FilterRules {
    /// 按用户配置编译规则。
    ///
    /// `patterns` 是**已去掉两端斜杠**的正则源串，与基线存进本地存储的
    /// 形态一致（`RuleFilterAdapter.write` 存的是 `RegExp.pattern`，
    /// `fromRuleTypeEntries` 在构造 `RegExp` 前就剥掉了 `/.../`）。
    ///
    /// # Errors
    /// 任何一条正则编不过、或用到两端语义不同的构造时返回
    /// [`ErrorKind::Unsupported`]。这是迁移期整条降级回基线用的
    /// 严格版本，现在只有 golden 与单测用它钉住「哪些正则两端一致」；
    /// 宿主用 [`Self::from_user_rules`]。
    pub fn compile(
        keywords: Vec<String>,
        patterns: &[String],
        uids: impl IntoIterator<Item = String>,
    ) -> Result<Self, DomainError> {
        let mut regexes = Vec::with_capacity(patterns.len());
        for (index, pattern) in patterns.iter().enumerate() {
            // 不带正则原文：它来自用户配置，可能含有个人信息。
            regexes.push(compile_user_pattern(
                pattern,
                &format!("第 {index} 条正则"),
            )?);
        }

        Ok(Self {
            keywords,
            regexes,
            uids: uids.into_iter().collect(),
        })
    }

    /// 按云端规则（弹幕屏蔽页同步下来的那一份）编译，基线
    /// `RuleFilter.fromRuleTypeEntries`：正则两端是 `/` 时去掉（`^/(.*)/$`），
    /// 关键词与用户原样。
    ///
    /// 与 [`Self::compile`] 不同，**这里逐条放弃**两端语义不同或编不过的
    /// 正则，返回被放弃的条数：现在没有「整条降级回基线」可退，
    /// 整份拒绝等于一条规则都不生效，比少一条更糟。调用方要把条数告诉用户。
    #[must_use]
    pub fn from_user_rules(
        keywords: &[String],
        patterns: &[String],
        uids: &[String],
    ) -> (Self, usize) {
        let mut regexes = Vec::with_capacity(patterns.len());
        let mut skipped = 0;
        for (index, raw) in patterns.iter().enumerate() {
            match compile_user_pattern(strip_slashes(raw), &format!("第 {index} 条正则")) {
                Ok(r) => regexes.push(r),
                Err(_) => skipped += 1,
            }
        }
        let rules = Self {
            keywords: keywords.to_vec(),
            regexes,
            uids: uids.iter().cloned().collect(),
        };
        (rules, skipped)
    }

    /// 规则条数。基线的 `filters.count`：为 0 时整个过滤步骤跳过。
    #[must_use]
    pub fn len(&self) -> usize {
        self.keywords.len() + self.regexes.len() + self.uids.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// 这条弹幕是否应被移除。字段与判定顺序同基线 `RuleFilter.remove`。
    #[must_use]
    pub fn removes(&self, elem: &DanmakuElem) -> bool {
        self.uids.contains(&elem.mid_hash)
            || self.keywords.iter().any(|k| elem.content.contains(k))
            || self.regexes.iter().any(|r| r.is_match(&elem.content))
    }
}

/// 基线 `RegExp(r'^/(.*)/$')`：整串以 `/` 开头、以 `/` 结尾（至少两个字符）
/// 时取中间；基线的 `.` 不跨行，中间含换行就不剥。
fn strip_slashes(raw: &str) -> &str {
    raw.strip_prefix('/')
        .and_then(|r| r.strip_suffix('/'))
        .filter(|inner| !inner.contains(['\n', '\r', '\u{2028}', '\u{2029}']))
        .unwrap_or(raw)
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::{FilterRules, divergent_construct};
    use bili_domain::danmaku::DanmakuElem;
    use bili_domain::error::ErrorKind;

    fn elem(content: &str, mid_hash: &str) -> DanmakuElem {
        DanmakuElem {
            content: content.to_owned(),
            mid_hash: mid_hash.to_owned(),
            ..DanmakuElem::default()
        }
    }

    #[test]
    fn user_rules_strip_slashes_and_skip_divergent_patterns() {
        let s = |v: &str| v.to_owned();
        let (rules, skipped) = FilterRules::from_user_rules(
            &[s("广告")],
            &[s("/^前方/"), s("高能$"), s(r"\d+"), s("/a\nb/")],
            &[s("deadbeef")],
        );
        // `\d` 两端语义不同，放弃；其余三条生效。
        assert_eq!(skipped, 1);
        assert_eq!(rules.len(), 5);
        assert!(rules.removes(&elem("前方注意", "x")));
        assert!(rules.removes(&elem("这里高能", "x")));
        assert!(rules.removes(&elem("有广告", "x")));
        assert!(rules.removes(&elem("无关", "deadbeef")));
        // 中间有换行的不剥斜杠（基线的 `.` 不跨行），按原串当正则。
        assert!(rules.removes(&elem("/a\nb/", "x")));
        assert!(!rules.removes(&elem("123", "x")));
    }

    #[test]
    fn strip_slashes_follows_baseline_pattern() {
        assert_eq!(super::strip_slashes("/abc/"), "abc");
        assert_eq!(super::strip_slashes("//"), "");
        assert_eq!(super::strip_slashes("/"), "/");
        assert_eq!(super::strip_slashes("abc/"), "abc/");
    }

    #[test]
    fn empty_rules_remove_nothing() {
        let rules = FilterRules::default();
        assert!(rules.is_empty());
        assert!(!rules.removes(&elem("前方高能", "a1b2")));
    }

    #[test]
    fn keyword_is_a_case_sensitive_substring() {
        // 基线用 String.contains，不折叠大小写——只有正则是大小写不敏感的。
        let rules = FilterRules::compile(vec!["AD".to_owned()], &[], []).expect("可编译");
        assert!(rules.removes(&elem("这是AD内容", "x")));
        assert!(!rules.removes(&elem("这是ad内容", "x")));
    }

    #[test]
    fn uid_matches_the_mid_hash() {
        let rules = FilterRules::compile(vec![], &[], ["deadbeef".to_owned()]).expect("可编译");
        assert!(rules.removes(&elem("无关内容", "deadbeef")));
        assert!(!rules.removes(&elem("无关内容", "cafebabe")));
    }

    #[test]
    fn regex_is_case_insensitive_like_the_baseline() {
        let rules = FilterRules::compile(vec![], &["^spam".to_owned()], []).expect("可编译");
        assert!(rules.removes(&elem("SPAM 来了", "x")));
        assert!(!rules.removes(&elem("不是 spam 开头", "x")));
    }

    #[test]
    fn rule_count_sums_all_three_kinds() {
        let rules = FilterRules::compile(
            vec!["a".to_owned(), "b".to_owned()],
            &["c".to_owned()],
            ["d".to_owned(), "d".to_owned()],
        )
        .expect("可编译");
        // UID 是集合，重复项只算一个——与基线的 Set 一致。
        assert_eq!(rules.len(), 4);
    }

    #[test]
    fn lookahead_is_rejected_instead_of_silently_dropped() {
        let err = FilterRules::compile(vec![], &["foo(?=bar)".to_owned()], [])
            .expect_err("Rust 不支持 lookahead");
        assert_eq!(err.kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn backreference_is_rejected() {
        let err = FilterRules::compile(vec![], &[r"(a)\1".to_owned()], [])
            .expect_err("Rust 不支持反向引用");
        assert_eq!(err.kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn unicode_shorthands_are_rejected() {
        for pattern in [r"\d+", r"[\w]", r"\bfoo\b", r"\S"] {
            let err = FilterRules::compile(vec![], &[pattern.to_owned()], [])
                .expect_err("语义不同，必须拒绝");
            assert_eq!(err.kind(), ErrorKind::Unsupported, "{pattern}");
        }
    }

    #[test]
    fn counted_repetition_is_rejected() {
        // `{n,m}` 的计数单位两端不同：一个 emoji 在基线里是 2，在 Rust 里是 1。
        let err = FilterRules::compile(vec![], &["^.{10,}$".to_owned()], [])
            .expect_err("计数单位不同，必须拒绝");
        assert_eq!(err.kind(), ErrorKind::Unsupported);
    }

    #[test]
    fn escaped_backslash_is_not_mistaken_for_a_shorthand() {
        // `\\d` 是「字面反斜杠 + 字母 d」，不是 `\d`。
        assert_eq!(divergent_construct(r"\\d"), None);
        assert_eq!(divergent_construct(r"\\\d"), Some(r"\d"));
        let rules = FilterRules::compile(vec![], &[r"\\d".to_owned()], []).expect("可编译");
        assert!(rules.removes(&elem(r"反斜杠\d 本身", "x")));
    }

    #[test]
    fn plain_regex_without_divergence_is_accepted() {
        assert_eq!(divergent_construct("^(前|后)方.*能$"), None);
        assert_eq!(divergent_construct(r"\."), None);
        assert_eq!(divergent_construct("[0-9]+"), None);
    }

    #[test]
    fn empty_pattern_matches_everything_like_the_baseline() {
        // 基线的 RegExp('') 对任何字符串 hasMatch 为真。
        let rules = FilterRules::compile(vec![], &[String::new()], []).expect("可编译");
        assert!(rules.removes(&elem("任何内容", "x")));
    }
}
