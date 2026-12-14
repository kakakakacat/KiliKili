//! Apple 图层胶水的 C ABI。上下文、缓冲池与时钟只在渲染线程访问；
//! 图层安装、位置与就绪查询只在 UI 线程访问（#784）。
#![allow(unsafe_code)]
use std::ffi::{c_char, c_int, c_uint, c_void};
unsafe extern "C" {
    pub fn kk_apple_cf_release(p: *mut c_void);
    pub fn kk_apple_mtl_texture(
        pb: *mut c_void,
        device: *mut c_void,
        keep: *mut *mut c_void,
    ) -> *mut c_void;
    pub fn kk_apple_gl_init() -> c_int;
    pub fn kk_apple_gl_make_current() -> c_int;
    pub fn kk_apple_gl_proc(name: *const c_char) -> *mut c_void;
    pub fn kk_apple_target_create(w: c_int, h: c_int, fbo: *mut c_uint) -> *mut c_void;
    pub fn kk_apple_target_pixbuf(target: *mut c_void) -> *mut c_void;
    pub fn kk_apple_target_free(target: *mut c_void);
    pub fn kk_apple_clock_init(tick: extern "C" fn(f64)) -> c_int;
    pub fn kk_apple_clock_set(rate: f32);
    pub fn kk_apple_wake();
    pub fn kk_apple_wait();
    pub fn kk_apple_layer_setup(view: *mut c_void) -> c_int;
    pub fn kk_apple_layer_set(seq: u64, x: f32, y: f32, w: f32, h: f32);
    pub fn kk_apple_layer_ready(seq: u64) -> c_int;
    pub fn kk_apple_present(pb: *mut c_void);
}
