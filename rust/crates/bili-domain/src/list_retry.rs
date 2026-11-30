//! 列表加载的自动重试规则（issue #376）。
//!
//! 接口偶尔会失败，或者首屏返回一个空列表，再请求一次就好了。以前要用户
//! 自己点「点击重试」，现在由宿主按这里的规则自动重试，用完次数仍不行才
//! 把错误 / 空态摆出来。Flutter（`CommonListController`）和 Slint 的
//! 所有列表都用这一份。
//!
//! 规则：
//! - **加载失败**（首屏或翻页）：最多自动重试 [`MAX_FAILURE_RETRIES`] 次，
//!   依次等 1 秒、3 秒。重试也不会变的错误不重试，见 [`is_retryable_failure`]。
//! - **首屏成功但为空**：重试 [`MAX_EMPTY_RETRIES`] 次，等 1 秒。确实有
//!   本来就空的列表，所以只多试一次。

use crate::error::ErrorKind;

/// 加载失败时最多自动重试几次。
pub const MAX_FAILURE_RETRIES: u32 = 2;

/// 首屏为空时最多自动重试几次。
pub const MAX_EMPTY_RETRIES: u32 = 1;

/// 第 n 次（从 0 起）失败重试前等多久。
const FAILURE_DELAYS_MS: [u32; MAX_FAILURE_RETRIES as usize] = [1_000, 3_000];

/// 首屏为空时重试前等多久。
const EMPTY_DELAY_MS: u32 = 1_000;

/// 业务码里重试也不会变的那些：
/// - `-101` 未登录 / 凭据失效，`-111` csrf 校验失败；
/// - `-400` 请求参数错，`-403` 无权限，`-404` / `404` 不存在；
/// - `-352` / `-412` 风控拦截：马上重试只会加重。
const NON_RETRYABLE_CODES: [i64; 8] = [-101, -111, -400, -403, -404, 404, -352, -412];

/// 这一次加载的结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListLoadOutcome {
    /// 加载失败。`kind` 来自 Rust 侧的 [`ErrorKind`]，宿主自己的网络层
    /// 报出来的错误没有分类就传 `None`；`code` 是接口的业务码（如果有）。
    Failed {
        kind: Option<ErrorKind>,
        code: Option<i64>,
    },
    /// 首屏请求成功，但列表为空。翻页为空是正常到底，不算。
    EmptyFirstPage,
}

/// 这种失败值不值得原样再请求一次。
#[must_use]
pub fn is_retryable_failure(kind: Option<ErrorKind>, code: Option<i64>) -> bool {
    if code.is_some_and(|c| NON_RETRYABLE_CODES.contains(&c)) {
        return false;
    }
    // 没有分类的（宿主网络层的错误）按可重试处理；有分类的看分类。
    kind.is_none_or(ErrorKind::is_retryable)
}

/// 已经自动重试过 `retries_done` 次之后，这次结果要不要再自动重试；
/// 要的话返回重试前等待的毫秒数，不要就返回 `None`（宿主照常展示结果）。
#[must_use]
pub fn auto_retry_delay_ms(outcome: ListLoadOutcome, retries_done: u32) -> Option<u32> {
    match outcome {
        ListLoadOutcome::Failed { kind, code } => {
            if !is_retryable_failure(kind, code) {
                return None;
            }
            FAILURE_DELAYS_MS.get(retries_done as usize).copied()
        }
        ListLoadOutcome::EmptyFirstPage => {
            (retries_done < MAX_EMPTY_RETRIES).then_some(EMPTY_DELAY_MS)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(kind: Option<ErrorKind>, code: Option<i64>) -> ListLoadOutcome {
        ListLoadOutcome::Failed { kind, code }
    }

    #[test]
    fn transient_failures_retry_twice_with_backoff() {
        let f = failed(Some(ErrorKind::Network), None);
        assert_eq!(auto_retry_delay_ms(f, 0), Some(1_000));
        assert_eq!(auto_retry_delay_ms(f, 1), Some(3_000));
        assert_eq!(auto_retry_delay_ms(f, 2), None);
    }

    #[test]
    fn unclassified_host_errors_are_retried() {
        assert_eq!(auto_retry_delay_ms(failed(None, None), 0), Some(1_000));
        assert_eq!(
            auto_retry_delay_ms(failed(None, Some(-500)), 0),
            Some(1_000)
        );
    }

    #[test]
    fn errors_that_retrying_cannot_fix_are_not_retried() {
        for code in NON_RETRYABLE_CODES {
            assert_eq!(
                auto_retry_delay_ms(failed(None, Some(code)), 0),
                None,
                "{code}"
            );
        }
        for kind in [
            ErrorKind::Auth,
            ErrorKind::Protocol,
            ErrorKind::Unsupported,
            ErrorKind::Cancelled,
        ] {
            assert_eq!(
                auto_retry_delay_ms(failed(Some(kind), None), 0),
                None,
                "{kind}"
            );
        }
        // 业务码优先于分类：Remote 本身可重试，但 -404 不行。
        assert_eq!(
            auto_retry_delay_ms(failed(Some(ErrorKind::Remote), Some(-404)), 0),
            None
        );
    }

    #[test]
    fn empty_first_page_retries_once() {
        let e = ListLoadOutcome::EmptyFirstPage;
        assert_eq!(auto_retry_delay_ms(e, 0), Some(1_000));
        assert_eq!(auto_retry_delay_ms(e, 1), None);
    }
}
