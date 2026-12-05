//! 线程局部变量：整个宿主只占一个系统 TLS 键（#448）。
//!
//! Rust 的 `aarch64-linux-android` 目标用模拟 TLS，标准库的 `thread_local!`
//! 每声明一个就占一个 pthread 键，而 bionic 一个进程总共只有 128 个左右，
//! Slint、tokio 等依赖还要用掉一批。宿主里每个页面都有自己的状态槽，八十来个
//! 声明一加载完，进程就以 `fatal runtime error: out of TLS keys` 直接 abort
//! （#448 真机实测：切到登录页的密码标签时崩）。
//!
//! 这里的 `ui_local!` 写法与 `thread_local!` 相同、语义也相同（每个线程一份，
//! 首次访问时初始化，线程退出时析构），只是所有声明共用一个真正的
//! `thread_local!`：一张按静态变量地址索引的表。常用的 `LocalKey` 方法
//! （`with`、`with_borrow(_mut)`、`set`、`take`）照抄签名，调用方不用改；
//! 用不到的（`replace`、`Cell::get` 等）没抄，要用时照 `LocalKey` 补。

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

thread_local! {
    static SLOTS: RefCell<HashMap<usize, Box<dyn Any>>> = RefCell::new(HashMap::new());
}

/// `ui_local!` 声明出来的变量。
pub struct UiLocal<T: 'static> {
    init: fn() -> T,
}

impl<T: 'static> UiLocal<T> {
    #[doc(hidden)]
    pub const fn new(init: fn() -> T) -> Self {
        Self { init }
    }

    /// 同 `LocalKey::with`。
    pub fn with<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        let key = std::ptr::from_ref(self) as usize;
        let lookup = || {
            SLOTS.with_borrow(|slots| {
                slots
                    .get(&key)
                    .and_then(|v| v.downcast_ref::<T>())
                    .map(std::ptr::from_ref)
            })
        };
        let ptr = match lookup() {
            Some(ptr) => ptr,
            None => {
                // 初始化时可能读别的槽，不能拿着表的借用调它。
                let value: Box<dyn Any> = Box::new((self.init)());
                SLOTS.with_borrow_mut(|slots| {
                    slots.entry(key).or_insert(value);
                });
                lookup().unwrap_or_else(|| unreachable!("刚插入的槽一定在"))
            }
        };
        // SAFETY: 槽一经插入，在本线程存活期间既不删除也不替换；值在 Box 里，
        // 表扩容只挪 Box 指针、不挪值。所以这个引用在闭包期间一直有效。
        #[allow(unsafe_code)]
        f(unsafe { &*ptr })
    }
}

impl<T: 'static> UiLocal<RefCell<T>> {
    pub fn with_borrow<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        self.with(|cell| f(&cell.borrow()))
    }

    pub fn with_borrow_mut<R>(&'static self, f: impl FnOnce(&mut T) -> R) -> R {
        self.with(|cell| f(&mut cell.borrow_mut()))
    }

    pub fn set(&'static self, value: T) {
        self.with(|cell| {
            cell.replace(value);
        });
    }

    /// 调用方只在极验 WebView（Windows / macOS / Android）与 `android_host`；
    /// Linux 上编不到它们。
    #[cfg_attr(
        not(any(windows, target_os = "macos", target_os = "android")),
        allow(dead_code)
    )]
    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(RefCell::take)
    }
}

impl<T: 'static> UiLocal<Cell<T>> {
    pub fn set(&'static self, value: T) {
        self.with(|cell| cell.set(value));
    }

    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(Cell::take)
    }

    pub fn get(&'static self) -> T
    where
        T: Copy,
    {
        self.with(Cell::get)
    }
}

/// 写法同 `thread_local!`：`ui_local! { static X: T = 表达式; }`，
/// 初始化表达式也可以是 `const { … }`。
macro_rules! ui_local {
    () => {};
    ($(#[$attr:meta])* $vis:vis static $name:ident: $t:ty = $init:expr; $($rest:tt)*) => {
        $(#[$attr])*
        $vis static $name: $crate::ui_local::UiLocal<$t> = $crate::ui_local::UiLocal::new({
            fn init() -> $t {
                $init
            }
            init
        });
        $crate::ui_local::ui_local!($($rest)*);
    };
    ($(#[$attr:meta])* $vis:vis static $name:ident: $t:ty = $init:expr) => {
        $crate::ui_local::ui_local!($(#[$attr])* $vis static $name: $t = $init;);
    };
}
pub(crate) use ui_local;

#[cfg(test)]
mod tests {
    use super::*;

    ui_local! {
        static COUNT: Cell<u32> = const { Cell::new(1) };
        static NAMES: RefCell<Vec<&'static str>> = RefCell::new(vec!["a"]);
        static DERIVED: RefCell<u32> = RefCell::new(COUNT.with(Cell::get) + 10);
    }

    #[test]
    fn behaves_like_thread_local() {
        assert_eq!(COUNT.with(Cell::get), 1);
        assert_eq!(COUNT.get(), 1);
        COUNT.set(6);
        NAMES.with_borrow_mut(|v| v.push("b"));
        assert_eq!(NAMES.with_borrow(Vec::len), 2);
        assert_eq!(NAMES.take(), vec!["a", "b"]);
        // 初始化里读别的槽（不能死锁在表的借用上）。
        assert_eq!(DERIVED.with_borrow(|v| *v), 16);
        // 另一个线程有自己的一份。
        std::thread::spawn(|| assert_eq!(COUNT.with(Cell::get), 1))
            .join()
            .unwrap_or_else(|_| panic!("子线程失败"));
        assert_eq!(COUNT.take(), 6);
    }
}
