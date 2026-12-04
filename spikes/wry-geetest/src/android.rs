//! NativeActivity 独占原生绘制；Wry 用同进程的独立 Activity，关闭后回到 Slint。
use std::{ptr::NonNull, sync::Mutex};

use jni::{
    JNIEnv,
    objects::{GlobalRef, JObject},
};
use raw_window_handle::{
    AndroidNdkWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle,
};

static VM: std::sync::OnceLock<jni::JavaVM> = std::sync::OnceLock::new();
static SLINT_ACTIVITY: Mutex<Option<GlobalRef>> = Mutex::new(None);
static PAGE: Mutex<String> = Mutex::new(String::new());
static WINDOW_MANAGER: Mutex<Option<GlobalRef>> = Mutex::new(None);
static HANDLE: Mutex<Option<wry::JniHandle>> = Mutex::new(None);

pub struct Manager(GlobalRef);

impl HasWindowHandle for Manager {
    fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
        // Wry 0.58 Android 把这个字段当 WindowManager jobject，而非 ANativeWindow。
        // 不能传 Slint 的真实 Surface 指针；GlobalRef 保证 JNI 对象活过 build。
        let pointer =
            NonNull::new(self.0.as_obj().as_raw().cast()).ok_or(HandleError::Unavailable)?;
        Ok(unsafe {
            WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(
                pointer,
            )))
        })
    }
}

pub fn window_manager() -> Manager {
    Manager(
        WINDOW_MANAGER
            .lock()
            .unwrap()
            .as_ref()
            .expect("Wry Activity 已注册 WindowManager")
            .clone(),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kilikili_wryprobe_WryActivity_setup(
    mut env: JNIEnv,
    activity: JObject,
) {
    let manager = env
        .call_method(
            &activity,
            "getWindowManager",
            "()Landroid/view/WindowManager;",
            &[],
        )
        .unwrap()
        .l()
        .unwrap();
    *WINDOW_MANAGER.lock().unwrap() = Some(env.new_global_ref(manager).unwrap());
    let activity = env.new_global_ref(activity).unwrap();
    let looper =
        ndk::looper::ThreadLooper::for_thread().expect("onCreate runs on Android UI looper");
    unsafe {
        wry::android_setup("dev/kilikili/wryprobe", env, &looper, activity);
    }
    let html = PAGE.lock().unwrap().clone();
    let view = super::builder(&html)
        .build(&window_manager())
        .expect("创建 Android Wry WebView");
    use wry::WebViewExtAndroid;
    *HANDLE.lock().unwrap() = Some(view.handle());
    super::VIEW.set(Some(view));
    super::report("系统 WebView 已创建");
}

// Wry 的宏导出 JNI 符号；Tao 的 Activity 回调没有使用，NativeActivity 由 Slint 管。
#[allow(dead_code)]
fn bindings() {
    wry::android_binding!(dev_kilikili, wryprobe);
}

pub fn close() {
    // IPC 从 WebView 的 Java Bridge 线程到达；先投到 UI Looper，再释放 UI 线程的句柄。
    if let Some(handle) = HANDLE.lock().unwrap().as_ref() {
        handle.exec(|env, activity, _webview| {
            super::VIEW.take();
            let _ = env.call_method(activity, "finish", "()V", &[]);
        });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_kilikili_wryprobe_WryActivity_dispose(
    _env: JNIEnv,
    _activity: JObject,
) {
    super::VIEW.take();
    HANDLE.lock().unwrap().take();
}

pub fn launch(html: &str) {
    *PAGE.lock().unwrap() = html.to_owned();
    let activity = SLINT_ACTIVITY.lock().unwrap().as_ref().unwrap().clone();
    let mut env = VM.get().unwrap().attach_current_thread().unwrap();
    env.call_method(activity.as_obj(), "openWebView", "()V", &[])
        .unwrap();
}

#[unsafe(no_mangle)]
fn android_main(app: slint::android::AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("kk-wry"),
    );
    let vm = unsafe { jni::JavaVM::from_raw(app.vm_as_ptr().cast()).unwrap() };
    let env = vm.attach_current_thread().unwrap();
    let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
    *SLINT_ACTIVITY.lock().unwrap() = Some(env.new_global_ref(activity).unwrap());
    drop(env);
    let _ = VM.set(vm);
    if let Err(error) = slint::android::init(app) {
        super::report(&format!("初始化失败: {error}"));
        return;
    }
    if let Err(error) = super::run() {
        super::report(&format!("宿主失败: {error}"));
    }
}
