//! 桌面入口。界面与业务都在库里（`src/lib.rs`），Android 从同一个库的
//! `android_main` 进来（#448），两端不分叉。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    kilikili_slint::run()
}
