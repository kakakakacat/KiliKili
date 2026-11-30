//! 列表自动重试规则的 Dart 导出（#376）。规则本身在
//! `bili_domain::list_retry`。

use bili_domain::list_retry::{ListLoadOutcome, auto_retry_delay_ms};
use flutter_rust_bridge::frb;

/// 一次列表加载之后要不要自动重试。
///
/// - `empty_first_page`：首屏成功但列表为空时传 `true`，`error_code` 忽略；
/// - 否则表示加载失败，`error_code` 是接口业务码（没有就传空）。Dart
///   侧的错误没有 Rust 的错误分类，按「未分类」处理。
/// - `retries_done`：这一轮已经自动重试过几次。
///
/// 返回重试前等待的毫秒数；返回空表示不再重试，照常展示结果。
#[frb(sync)]
#[must_use]
pub fn list_auto_retry_delay_ms(
    empty_first_page: bool,
    error_code: Option<i64>,
    retries_done: u32,
) -> Option<u32> {
    let outcome = if empty_first_page {
        ListLoadOutcome::EmptyFirstPage
    } else {
        ListLoadOutcome::Failed {
            kind: None,
            code: error_code,
        }
    };
    auto_retry_delay_ms(outcome, retries_done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_to_the_domain_rule() {
        assert_eq!(list_auto_retry_delay_ms(false, None, 0), Some(1_000));
        assert_eq!(list_auto_retry_delay_ms(false, Some(-101), 0), None);
        assert_eq!(list_auto_retry_delay_ms(true, Some(-101), 0), Some(1_000));
        assert_eq!(list_auto_retry_delay_ms(true, None, 1), None);
    }
}
