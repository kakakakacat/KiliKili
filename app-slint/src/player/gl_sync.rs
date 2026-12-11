//! 替 libmpv 管它漏掉的 `GLsync`（#797）。
//!
//! ## 漏在哪
//!
//! mpv 0.41.0 的 libmpv 渲染接口每画一帧都在 `ra_gl_ctx_submit_frame` 里
//! `glFenceSync` 一次、追加进 `vsync_fences`，而回收它们的
//! `ra_gl_ctx_swap_buffers` 只有 mpv 自己的窗口后端会调——libmpv 下由宿主
//! 交换缓冲，这个函数永远不跑，fence 只增不减，卸载时也只释放数组、不删
//! fence。桌面驱动上 `GLsync` 只占一点内存；Adreno 上每个 `GLsync` 背后是
//! 一个 sync_file fd（`gsl_syncobj_create`），按片源帧率每秒漏几十个，五分钟
//! 左右撞上 32768 的 fd 上限，解码、窗口取 fence 全部失败，界面卡死。
//! 真机（2304FPN6DC）上用 simpleperf 抓 `dma_fence_init` 的调用栈确认：一半
//! 来自 `eglSwapBuffers`（正常，交给 SurfaceFlinger），另一半来自
//! `mpv_render_context_render` 里那次 `glFenceSync(GL_SYNC_GPU_COMMANDS_COMPLETE, 0)`。
//!
//! 上游 2025-02-25 拿掉 external swapchain（mpv `5ae0e0ff9a`）后引入，
//! 2026-01-23 修掉（`f74adc4243`「opengl/context: require swap_buffers param
//! for FenceSync」），修复随 v0.42.0 发布。Android 用的 libmpv
//! （`android-build.sh` 的 `LIBMPV_URL`）截至 20260930 仍是 0.41.0。
//!
//! ## 怎么绕
//!
//! mpv 的 GL 函数全经我们的 `get_proc_address` 取。给它的 `glFenceSync` /
//! `glClientWaitSync` / `glDeleteSync` 换成这里的三个函数：发给 mpv 的是自增、
//! 永不复用的 id，真正的 `GLsync` 记在 [`Ledger`] 里；最近的 [`KEEP`] 个之外、
//! GPU 已经做完的，由我们替 mpv 删掉。mpv 之后再问到被删的 id，等待一律回
//! 「已 signaled」（删之前确认过），删除当作无事。id 不复用，所以不会出现
//! 「mpv 删旧 fence 删到别人新建的同号 fence」。
//!
//! 不能干脆不给 `glFenceSync`：ES 3.0 起这组函数是核心功能，mpv 取不到就整个
//! GL 初始化失败。mpv 自己的 PBO fence（`ra_gl.c`，软解直接渲染时用）也走
//! 这里，它们照常被 mpv 等待、删除，记账同样成立。
//!
//! **随哪个切片删**：所有平台用到的 libmpv 都 ≥ 0.42.0（Android 换掉
//! `LIBMPV_URL` 那一版）之后，这个模块连同 `mpv.rs` 里的拦截一起删。修好的 mpv
//! 不再建这种 fence，留着也无害，只是多一层转发。

// GL 函数指针只能经 unsafe 调用；mpv 只在渲染线程、上下文 current 时调它们。
#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::ffi::{CStr, c_void};
use std::sync::Mutex;

/// 留着不删的最近几个 fence。mpv 的 `swapchain-depth` 默认就是 3，它本来
/// 打算也只留这么多。
pub(super) const KEEP: usize = 3;

const GL_ALREADY_SIGNALED: u32 = 0x911A;
const GL_CONDITION_SATISFIED: u32 = 0x911C;

/// 真正的 GL 同步对象操作。抽出来是为了让记账逻辑能脱离 GL 单测。
pub(super) trait SyncApi {
    /// `glClientWaitSync(sync, 0, 0)`：不等、不刷，只问做完没有。
    fn is_signaled(&self, sync: usize) -> bool;
    fn delete(&self, sync: usize);
}

/// mpv 手里的 id → 真正的 `GLsync`（按建的先后排）。
#[derive(Default)]
pub(super) struct Ledger {
    next: usize,
    live: VecDeque<(usize, usize)>,
}

impl Ledger {
    /// 记下新建的 `sync`，返回发给 mpv 的 id（从 1 起，永不为 0、永不复用）；
    /// 顺带删掉超出 [`KEEP`] 且已做完的旧 fence。
    pub(super) fn insert(&mut self, sync: usize, api: &impl SyncApi) -> usize {
        self.next += 1;
        let id = self.next;
        self.live.push_back((id, sync));
        // 最老的还没做完就停：后面的更不会先做完，下一帧再看。
        while self.live.len() > KEEP {
            let Some(&(_, oldest)) = self.live.front() else {
                break;
            };
            if !api.is_signaled(oldest) {
                break;
            }
            api.delete(oldest);
            self.live.pop_front();
        }
        id
    }

    /// mpv 要等的那个 id 对应的真 fence；`None` 表示已被我们删掉（删之前确认
    /// 过已做完）。
    pub(super) fn get(&self, id: usize) -> Option<usize> {
        self.live.iter().find(|(i, _)| *i == id).map(|&(_, s)| s)
    }

    /// mpv 删 id：还在账上就交出真 fence 让调用方删，已被我们删过就是 `None`。
    pub(super) fn remove(&mut self, id: usize) -> Option<usize> {
        let at = self.live.iter().position(|(i, _)| *i == id)?;
        self.live.remove(at).map(|(_, s)| s)
    }

    /// 全部交出（render context 释放后，mpv 不会再删的那些）。
    pub(super) fn drain(&mut self) -> Vec<usize> {
        self.live.drain(..).map(|(_, s)| s).collect()
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.live.len()
    }
}

type FenceSyncFn = unsafe extern "system" fn(u32, u32) -> *const c_void;
type ClientWaitSyncFn = unsafe extern "system" fn(*const c_void, u32, u64) -> u32;
type DeleteSyncFn = unsafe extern "system" fn(*const c_void);

/// 驱动的三个函数。存成 `usize` 好放进 `static Mutex`。
#[derive(Clone, Copy)]
struct Real {
    fence: usize,
    wait: usize,
    delete: usize,
}

impl Real {
    fn fence_fn(self) -> FenceSyncFn {
        // SAFETY: `fence` 是驱动给的 `glFenceSync` 地址，非空（见 `intercept`）。
        unsafe { std::mem::transmute::<usize, FenceSyncFn>(self.fence) }
    }
    fn wait_fn(self) -> ClientWaitSyncFn {
        // SAFETY: 同上，`glClientWaitSync`。
        unsafe { std::mem::transmute::<usize, ClientWaitSyncFn>(self.wait) }
    }
    fn delete_fn(self) -> DeleteSyncFn {
        // SAFETY: 同上，`glDeleteSync`。
        unsafe { std::mem::transmute::<usize, DeleteSyncFn>(self.delete) }
    }
}

impl SyncApi for Real {
    fn is_signaled(&self, sync: usize) -> bool {
        // SAFETY: 渲染线程、上下文 current（mpv 只在那里调 glFenceSync）；
        // sync 是驱动建的、还没删的同步对象。
        let r = unsafe { (self.wait_fn())(sync as *const c_void, 0, 0) };
        r == GL_ALREADY_SIGNALED || r == GL_CONDITION_SATISFIED
    }
    fn delete(&self, sync: usize) {
        // SAFETY: 同上；每个真 fence 只会被删一次（删时已从账上拿掉）。
        unsafe { (self.delete_fn())(sync as *const c_void) }
    }
}

struct State {
    real: Option<Real>,
    ledger: Ledger,
}

/// mpv 的 GL 调用只在渲染线程上，锁不会有争用；用 `Mutex` 只是为了能放进
/// `static`（拦截函数是裸 C 回调，拿不到别的上下文）。
static STATE: Mutex<State> = Mutex::new(State {
    real: None,
    ledger: Ledger {
        next: 0,
        live: VecDeque::new(),
    },
});

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.lock().ok().map(|mut s| f(&mut s))
}

/// mpv 解析 GL 函数时先问这里：是那三个就返回替身，否则 `None` 照常转发。
/// 三个真函数缺一个就整组不拦（返回 `None`），mpv 拿到的与原来一样。
pub(super) fn intercept(
    name: &CStr,
    loader: &dyn Fn(&CStr) -> *const c_void,
) -> Option<*mut c_void> {
    let shim: *mut c_void = match name.to_bytes() {
        b"glFenceSync" => fence_sync as FenceSyncFn as *mut c_void,
        b"glClientWaitSync" => client_wait_sync as ClientWaitSyncFn as *mut c_void,
        b"glDeleteSync" => delete_sync as DeleteSyncFn as *mut c_void,
        _ => return None,
    };
    let real = Real {
        fence: loader(c"glFenceSync") as usize,
        wait: loader(c"glClientWaitSync") as usize,
        delete: loader(c"glDeleteSync") as usize,
    };
    if real.fence == 0 || real.wait == 0 || real.delete == 0 {
        return None;
    }
    with_state(|s| s.real = Some(real))?;
    Some(shim)
}

/// render context 释放之后、GL 上下文还 current 时调：删掉 mpv 留下不管的
/// fence（0.41 卸载时只释放数组，不删 fence）。
pub(super) fn release_all() {
    let Some((Some(real), leftover)) = with_state(|s| (s.real, s.ledger.drain())) else {
        return;
    };
    for sync in leftover {
        real.delete(sync);
    }
}

unsafe extern "system" fn fence_sync(condition: u32, flags: u32) -> *const c_void {
    with_state(|s| {
        let real = s.real?;
        // SAFETY: mpv 在渲染线程、上下文 current 时调用；参数原样转给驱动。
        let sync = unsafe { (real.fence_fn())(condition, flags) } as usize;
        (sync != 0).then(|| s.ledger.insert(sync, &real) as *const c_void)
    })
    .flatten()
    .unwrap_or(std::ptr::null())
}

unsafe extern "system" fn client_wait_sync(id: *const c_void, flags: u32, timeout: u64) -> u32 {
    with_state(|s| {
        let real = s.real?;
        let sync = s.ledger.get(id as usize)?;
        // SAFETY: 同上；sync 还在账上，没被删过。
        Some(unsafe { (real.wait_fn())(sync as *const c_void, flags, timeout) })
    })
    .flatten()
    // 不在账上：被我们删掉了，删之前确认过已做完。
    .unwrap_or(GL_ALREADY_SIGNALED)
}

unsafe extern "system" fn delete_sync(id: *const c_void) {
    let _ = with_state(|s| {
        let real = s.real?;
        let sync = s.ledger.remove(id as usize)?;
        real.delete(sync);
        Some(())
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashSet;

    /// 假 GL：记下哪些 fence 做完了、哪些被删了。
    #[derive(Default)]
    struct FakeGl {
        signaled: RefCell<HashSet<usize>>,
        deleted: RefCell<Vec<usize>>,
    }

    impl SyncApi for FakeGl {
        fn is_signaled(&self, sync: usize) -> bool {
            self.signaled.borrow().contains(&sync)
        }
        fn delete(&self, sync: usize) {
            assert!(
                !self.deleted.borrow().contains(&sync),
                "fence {sync} 被删了两次"
            );
            self.deleted.borrow_mut().push(sync);
        }
    }

    impl FakeGl {
        fn signal(&self, sync: usize) {
            self.signaled.borrow_mut().insert(sync);
        }
    }

    #[test]
    fn fences_mpv_never_deletes_stay_bounded() {
        let gl = FakeGl::default();
        let mut ledger = Ledger::default();
        for sync in 100..1100 {
            // GPU 跟得上：上一帧的 fence 在下一帧建之前已做完。
            gl.signal(sync - 1);
            ledger.insert(sync, &gl);
            assert!(
                ledger.len() <= KEEP + 1,
                "第 {sync} 帧账上有 {}",
                ledger.len()
            );
        }
        assert!(gl.deleted.borrow().len() >= 1000 - KEEP - 1);
    }

    #[test]
    fn unfinished_fences_are_not_deleted() {
        let gl = FakeGl::default();
        let mut ledger = Ledger::default();
        for sync in 1..=10 {
            ledger.insert(sync, &gl);
        }
        assert!(gl.deleted.borrow().is_empty());
        assert_eq!(ledger.len(), 10);
        // 做完之后，下一次建 fence 时一次清掉超出 KEEP 的。
        (1..=10).for_each(|s| gl.signal(s));
        ledger.insert(11, &gl);
        assert_eq!(ledger.len(), KEEP);
    }

    #[test]
    fn ids_are_never_zero_or_reused_even_if_the_driver_reuses_handles() {
        let gl = FakeGl::default();
        let mut ledger = Ledger::default();
        let a = ledger.insert(7, &gl);
        assert_eq!(ledger.remove(a), Some(7));
        let b = ledger.insert(7, &gl);
        assert_ne!(a, 0);
        assert_ne!(a, b);
        // mpv 拿着旧 id 再删一次：删不到驱动复用了同一句柄的新 fence。
        assert_eq!(ledger.remove(a), None);
        assert_eq!(ledger.get(b), Some(7));
    }

    #[test]
    fn retired_ids_read_as_gone() {
        let gl = FakeGl::default();
        let mut ledger = Ledger::default();
        let first = ledger.insert(1, &gl);
        gl.signal(1);
        for sync in 2..=(KEEP + 1) {
            ledger.insert(sync, &gl);
        }
        assert_eq!(*gl.deleted.borrow(), vec![1]);
        assert_eq!(ledger.get(first), None);
        assert_eq!(ledger.remove(first), None);
    }

    #[test]
    fn drain_hands_back_everything_left() {
        let gl = FakeGl::default();
        let mut ledger = Ledger::default();
        ledger.insert(5, &gl);
        ledger.insert(6, &gl);
        assert_eq!(ledger.drain(), vec![5, 6]);
        assert_eq!(ledger.len(), 0);
    }
}
