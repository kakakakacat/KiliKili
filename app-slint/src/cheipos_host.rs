//! Cheip OS（平板 / 手机上的 Linux 系统）的屏幕方向。
//!
//! Wayland 没有「请把屏幕转过来」的标准请求，锁定方向时窗口全屏也只是竖着
//! 全屏。Cheip OS 的界面为此开了一个本地接口：连上
//! `$XDG_RUNTIME_DIR/cheip-rotate.sock`，写一行 `landscape` 或 `portrait`；
//! **连接开着请求就有效，断开即撤销**，所以程序崩溃也不会把屏幕留在横屏。
//!
//! 别的 Linux 桌面没有这个 socket，连不上就什么也不做。

use std::cell::RefCell;
use std::io::Write;
use std::os::unix::net::UnixStream;

use bili_core::screen_orientation::Orientation;

thread_local! {
    /// 当前请求占着的连接。
    static REQUEST: RefCell<Option<UnixStream>> = const { RefCell::new(None) };
}

/// 协议里的词；`None` 表示撤销请求，交回系统自己决定。
fn word(o: Orientation) -> Option<&'static str> {
    match o {
        Orientation::Landscape => Some("landscape\n"),
        Orientation::Portrait => Some("portrait\n"),
        Orientation::Unchanged | Orientation::Any => None,
    }
}

pub fn set_orientation(o: Orientation) {
    let Some(word) = word(o) else {
        return release();
    };
    REQUEST.with_borrow_mut(|request| {
        if request.is_none() {
            *request = std::env::var_os("XDG_RUNTIME_DIR").and_then(|dir| {
                UnixStream::connect(std::path::Path::new(&dir).join("cheip-rotate.sock")).ok()
            });
        }
        // 写失败说明系统界面重启过，旧连接已经作废。
        if request
            .as_mut()
            .is_some_and(|s| s.write_all(word.as_bytes()).is_err())
        {
            *request = None;
        }
    });
}

/// 撤销请求：屏幕回到系统自己的方向（锁定时竖屏，否则随重力）。
pub fn release() {
    REQUEST.set(None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fixed_direction_is_asked_for() {
        assert_eq!(word(Orientation::Landscape), Some("landscape\n"));
        assert_eq!(word(Orientation::Portrait), Some("portrait\n"));
        assert_eq!(word(Orientation::Unchanged), None);
        assert_eq!(word(Orientation::Any), None);
    }
}
