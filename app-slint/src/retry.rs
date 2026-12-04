//! 列表加载的自动重试（#376）。
//!
//! 什么时候重试、最多几次、每次等多久都在 `bili_domain::list_retry`，
//! 与 Flutter 共用；这里只负责照做：失败或首屏为空时等一会儿再取一次，
//! 期间页面保持「加载中」，次数用完才把结果交给页面。
//!
//! 各页的取数函数原先直接把错误转成 `String`，丢了分类和业务码；改成
//! [`LoadError`]，`?` 照写（`From<DomainError>`），页面上显示的仍是那句话。

use std::fmt;
use std::future::Future;
use std::time::Duration;

use bili_domain::error::{DomainError, ErrorKind};
use bili_domain::list_retry::{ListLoadOutcome, auto_retry_delay_ms};
use slint::SharedString;

/// 一次加载失败：给人看的那句话，加上判断要不要重试用的分类与业务码。
#[derive(Debug, Clone)]
pub struct LoadError {
    pub message: String,
    pub kind: Option<ErrorKind>,
    pub code: Option<i64>,
}

impl From<DomainError> for LoadError {
    fn from(e: DomainError) -> Self {
        // 未登录 / 登录失效（-101）的统一提示（#408）：各页照旧显示自己的
        // 错误，另外弹一条轻提示告诉用户该去登录了。
        crate::login::note_error_code(e.code());
        // 响应结构对不上之类的未处理错误记进错误日志（#614，规则在 Rust）。
        crate::error_log::report_domain(e.kind(), e.detail(), e.code());
        Self {
            message: e.detail().to_owned(),
            kind: Some(e.kind()),
            code: e.code(),
        }
    }
}

/// 宿主自己判出来的失败（没取到签名密钥之类），不带分类，按可重试处理。
impl From<&str> for LoadError {
    fn from(message: &str) -> Self {
        Self {
            message: message.to_owned(),
            kind: None,
            code: None,
        }
    }
}

impl LoadError {
    /// 重试也不会变的失败（例如不支持的类型），不自动重试。
    pub fn fatal(message: &str) -> Self {
        Self {
            message: message.to_owned(),
            kind: Some(ErrorKind::Unsupported),
            code: None,
        }
    }
}

impl From<LoadError> for SharedString {
    fn from(e: LoadError) -> Self {
        e.message.into()
    }
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// 能拿来判断要不要重试的错误。
pub trait Failure {
    fn kind(&self) -> Option<ErrorKind>;
    fn code(&self) -> Option<i64>;
}

impl Failure for LoadError {
    fn kind(&self) -> Option<ErrorKind> {
        self.kind
    }
    fn code(&self) -> Option<i64> {
        self.code
    }
}

impl Failure for DomainError {
    fn kind(&self) -> Option<ErrorKind> {
        Some(DomainError::kind(self))
    }
    fn code(&self) -> Option<i64> {
        DomainError::code(self)
    }
}

/// 取一次；失败或（首屏时）为空就按规则等一会儿再取，直到成功、
/// 规则说不再重试为止，返回最后一次的结果。
///
/// - `label`：日志里用的名字；
/// - `first_page`：只有首屏才把「为空」当成要重试；
/// - `is_empty`：这次成功的结果算不算空列表。
pub async fn auto_retry<T, E, F, Fut>(
    label: &str,
    first_page: bool,
    is_empty: impl Fn(&T) -> bool,
    mut attempt: F,
) -> Result<T, E>
where
    E: Failure + fmt::Display,
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, E>>,
{
    let mut retries = 0;
    loop {
        let result = attempt().await;
        let outcome = match &result {
            Ok(v) if first_page && is_empty(v) => ListLoadOutcome::EmptyFirstPage,
            Ok(_) => return result,
            Err(e) => ListLoadOutcome::Failed {
                kind: e.kind(),
                code: e.code(),
            },
        };
        let Some(ms) = auto_retry_delay_ms(outcome, retries) else {
            return result;
        };
        match &result {
            Err(e) => eprintln!(
                "[retry] {label} 失败（{e}），{ms} ms 后第 {} 次重试",
                retries + 1
            ),
            Ok(_) => eprintln!(
                "[retry] {label} 首屏为空，{ms} ms 后第 {} 次重试",
                retries + 1
            ),
        }
        tokio::time::sleep(Duration::from_millis(u64::from(ms))).await;
        retries += 1;
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn block_on<F: Future>(f: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .start_paused(true)
            .build()
            .expect("runtime")
            .block_on(f)
    }

    #[test]
    fn retries_transient_failures_then_succeeds() {
        let calls = Cell::new(0);
        let r: Result<Vec<i32>, LoadError> = block_on(auto_retry("t", true, Vec::is_empty, || {
            calls.set(calls.get() + 1);
            let n = calls.get();
            async move {
                if n < 3 {
                    Err(LoadError::from("断网"))
                } else {
                    Ok(vec![1])
                }
            }
        }));
        assert_eq!(r.expect("ok"), vec![1]);
        assert_eq!(calls.get(), 3);
    }

    #[test]
    fn gives_up_after_the_rule_says_so() {
        let calls = Cell::new(0);
        let r: Result<Vec<i32>, LoadError> = block_on(auto_retry("t", true, Vec::is_empty, || {
            calls.set(calls.get() + 1);
            async { Err(LoadError::from("断网")) }
        }));
        assert!(r.is_err());
        assert_eq!(calls.get(), 3, "一次 + 两次重试");
    }

    #[test]
    fn auth_failures_are_not_retried() {
        let calls = Cell::new(0);
        let r: Result<Vec<i32>, DomainError> =
            block_on(auto_retry("t", true, Vec::is_empty, || {
                calls.set(calls.get() + 1);
                async { Err(DomainError::with_code(ErrorKind::Remote, "未登录", -101)) }
            }));
        assert!(r.is_err());
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn empty_first_page_is_retried_once_but_later_pages_are_not() {
        let calls = Cell::new(0);
        let r: Result<Vec<i32>, LoadError> = block_on(auto_retry("t", true, Vec::is_empty, || {
            calls.set(calls.get() + 1);
            async { Ok(Vec::new()) }
        }));
        assert!(r.expect("ok").is_empty());
        assert_eq!(calls.get(), 2);

        calls.set(0);
        let _: Result<Vec<i32>, LoadError> =
            block_on(auto_retry("t", false, Vec::is_empty, || {
                calls.set(calls.get() + 1);
                async { Ok(Vec::new()) }
            }));
        assert_eq!(calls.get(), 1);
    }
}
