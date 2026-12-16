//! Android 宿主胶水（#448）：只做平台调用，不放业务规则（AGENTS.md §2）。
//!
//! - 标准输出 / 错误转进 logcat（tag `KiliKili`）：宿主里到处是 `eprintln!`，
//!   NativeActivity 下它们默认写进 /dev/null，出了问题什么都看不到。
//! - 应用私有目录：`store.rs`、`credentials.rs`、`disk_cache.rs` 在桌面读环境
//!   变量，Android 没有那些变量，改由这里给出 `Context.getFilesDir()` 一族。
//! - 剪贴板：arboard 没有 Android 后端，走 `ClipboardManager`。
//! - 极验（#410）：见 [`webview`]。
//! - 分享、文件选择（SAF）、屏幕方向 / 全屏 / 常亮、画中画、外部链接：Java 那半
//!   在 `MainActivity.kt`，这里是调它的方法和它回调的 `native*`（#448）。
//! - 插帧（#219）的平台读数：刷新率请求与回调、温控，见 [`frame_rate`] 一节。
//!
//! JNI 调用统一经 [`with_env`]：出了 Java 异常就清掉并转成 `Err`，不让异常
//! 挂在线程上把下一次调用一起带崩。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use jni::objects::{GlobalRef, JObject, JObjectArray, JString, JValue};
use jni::sys::jboolean;
use jni::{JNIEnv, JavaVM};
use slint::android::AndroidApp;

static VM: OnceLock<JavaVM> = OnceLock::new();
static ACTIVITY: OnceLock<GlobalRef> = OnceLock::new();
static FILES_DIR: OnceLock<PathBuf> = OnceLock::new();

/// 在 `slint::android::init` 之前调一次。
pub fn init(app: &AndroidApp) {
    redirect_stdio();
    APP.with_borrow_mut(|slot| *slot = Some(app.clone()));
    if let Some(dir) = app.internal_data_path() {
        let _ = FILES_DIR.set(dir);
    }
    // SAFETY: 两个指针都由 android-activity 给出，在进程存活期间有效。
    #[allow(unsafe_code)]
    let vm = match unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) } {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("取 JavaVM 失败：{e}");
            return;
        }
    };
    let activity = vm.attach_current_thread().and_then(|env| {
        // SAFETY: 同上；这里立刻转成 GlobalRef，不持有局部引用。
        #[allow(unsafe_code)]
        let activity = unsafe { JObject::from_raw(app.activity_as_ptr().cast()) };
        env.new_global_ref(activity)
    });
    match activity {
        Ok(activity) => {
            let _ = ACTIVITY.set(activity);
        }
        Err(e) => eprintln!("取 Activity 失败：{e}"),
    }
    let _ = VM.set(vm);
}

/// 进程的 JavaVM 指针，交给 libmpv 里的 FFmpeg 用（mediacodec 硬解）。
pub fn java_vm_ptr() -> Option<*mut std::ffi::c_void> {
    VM.get().map(|vm| vm.get_java_vm_pointer().cast())
}

/// 应用私有的数据目录（`/data/user/0/<包名>/files`）。
pub fn data_dir() -> Option<PathBuf> {
    FILES_DIR.get().cloned()
}

/// 应用私有的缓存目录，与 `Context.getCacheDir()` 同一个位置：系统存储紧张
/// 时可以清它，封面缓存放这里正合适。
pub fn cache_dir() -> Option<PathBuf> {
    FILES_DIR
        .get()
        .and_then(|d| d.parent())
        .map(|d| d.join("cache"))
}

/// 应用专属的外部存储（`Context.getExternalFilesDir(null)`）；外部存储不可用时为 `None`。
pub fn external_files_dir() -> Option<PathBuf> {
    with_env(|env, activity| {
        let dir = env
            .call_method(
                activity,
                "getExternalFilesDir",
                "(Ljava/lang/String;)Ljava/io/File;",
                &[JValue::Object(&JObject::null())],
            )?
            .l()?;
        if dir.is_null() {
            return Ok(None);
        }
        let path = env
            .call_method(&dir, "getAbsolutePath", "()Ljava/lang/String;", &[])?
            .l()?;
        Ok(Some(PathBuf::from(String::from(
            env.get_string(&JString::from(path))?,
        ))))
    })
    .ok()
    .flatten()
}

fn with_env<T>(
    f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>,
) -> Result<T, String> {
    let vm = VM.get().ok_or("JVM 未就绪")?;
    let activity = ACTIVITY.get().ok_or("Activity 未就绪")?;
    let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
    let result = f(&mut env, activity.as_obj());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    result.map_err(|e| e.to_string())
}

fn clipboard_manager<'a>(
    env: &mut JNIEnv<'a>,
    activity: &JObject,
) -> jni::errors::Result<JObject<'a>> {
    let name = env.new_string("clipboard")?;
    env.call_method(
        activity,
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &[JValue::Object(&name)],
    )?
    .l()
}

pub fn set_clipboard(text: &str) -> Result<(), String> {
    with_env(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        let label = env.new_string("KiliKili")?;
        let text = env.new_string(text)?;
        let clip = env
            .call_static_method(
                "android/content/ClipData",
                "newPlainText",
                "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                &[JValue::Object(&label), JValue::Object(&text)],
            )?
            .l()?;
        env.call_method(
            &manager,
            "setPrimaryClip",
            "(Landroid/content/ClipData;)V",
            &[JValue::Object(&clip)],
        )?;
        Ok(())
    })
}

/// 「保存为图片」（#659）：把已写好的图片文件插进系统相册
/// （`MediaStore.Images.Media.insertImage`，`title` 作标题与描述）。Android 10
/// 起不需要存储权限；更早的系统要 `WRITE_EXTERNAL_STORAGE`，没有时会失败。
pub fn save_image_to_gallery(path: &Path, title: &str) -> Result<(), String> {
    let path = path.to_str().ok_or("路径不是 UTF-8")?.to_owned();
    let inserted = with_env(|env, activity| {
        let resolver = env
            .call_method(
                activity,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )?
            .l()?;
        let jpath = env.new_string(&path)?;
        let jtitle = env.new_string(title)?;
        let uri = env
            .call_static_method(
                "android/provider/MediaStore$Images$Media",
                "insertImage",
                "(Landroid/content/ContentResolver;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
                &[
                    JValue::Object(&resolver),
                    JValue::Object(&jpath),
                    JValue::Object(&jtitle),
                    JValue::Object(&jtitle),
                ],
            )?
            .l()?;
        Ok(!uri.is_null())
    })?;
    if inserted {
        Ok(())
    } else {
        Err("系统相册没有接收这张图".to_owned())
    }
}

/// 「保存图片」（#799 看大图）：把原图字节**原样**写进系统相册的
/// `Pictures/KiliKili`。
///
/// 不用上面的 [`save_image_to_gallery`]：`insertImage` 会先解成 Bitmap 再
/// 重新压成 JPEG，GIF 存进去就不动了、PNG 也丢透明。Android 10（API 29）起
/// 走 `MediaStore` 插一条记录、往它的输出流里写原字节，不需要存储权限；更老的
/// 系统没有 `RELATIVE_PATH`，退回 `insertImage`（动图存成静图），`fallback`
/// 是写好的临时文件路径。
pub fn save_bytes_to_gallery(
    bytes: &[u8],
    name: &str,
    mime: &str,
    fallback: &Path,
) -> Result<(), String> {
    let sdk = with_env(|env, _| {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()
    })?;
    if sdk < 29 {
        std::fs::write(fallback, bytes).map_err(|e| e.to_string())?;
        let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
        let result = save_image_to_gallery(fallback, stem);
        let _ = std::fs::remove_file(fallback);
        return result;
    }
    let inserted = with_env(|env, activity| {
        let resolver = env
            .call_method(
                activity,
                "getContentResolver",
                "()Landroid/content/ContentResolver;",
                &[],
            )?
            .l()?;
        let values = env.new_object("android/content/ContentValues", "()V", &[])?;
        for (key, value) in [
            ("_display_name", name),
            ("mime_type", mime),
            ("relative_path", "Pictures/KiliKili"),
        ] {
            let k = env.new_string(key)?;
            let v = env.new_string(value)?;
            env.call_method(
                &values,
                "put",
                "(Ljava/lang/String;Ljava/lang/String;)V",
                &[JValue::Object(&k), JValue::Object(&v)],
            )?;
        }
        let collection = env
            .get_static_field(
                "android/provider/MediaStore$Images$Media",
                "EXTERNAL_CONTENT_URI",
                "Landroid/net/Uri;",
            )?
            .l()?;
        let uri = env
            .call_method(
                &resolver,
                "insert",
                "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;",
                &[JValue::Object(&collection), JValue::Object(&values)],
            )?
            .l()?;
        if uri.is_null() {
            return Ok(false);
        }
        let stream = env
            .call_method(
                &resolver,
                "openOutputStream",
                "(Landroid/net/Uri;)Ljava/io/OutputStream;",
                &[JValue::Object(&uri)],
            )?
            .l()?;
        if stream.is_null() {
            return Ok(false);
        }
        let array = env.byte_array_from_slice(bytes)?;
        env.call_method(&stream, "write", "([B)V", &[JValue::Object(&array)])?;
        env.call_method(&stream, "close", "()V", &[])?;
        Ok(true)
    })?;
    if inserted {
        Ok(())
    } else {
        Err("系统相册没有接收这张图".to_owned())
    }
}

/// 没有文字时为空串（与桌面 `share::read_text` 一致）。
pub fn clipboard_text() -> Result<String, String> {
    with_env(|env, activity| {
        let manager = clipboard_manager(env, activity)?;
        let clip = env
            .call_method(
                &manager,
                "getPrimaryClip",
                "()Landroid/content/ClipData;",
                &[],
            )?
            .l()?;
        if clip.is_null() {
            return Ok(String::new());
        }
        let count = env.call_method(&clip, "getItemCount", "()I", &[])?.i()?;
        if count < 1 {
            return Ok(String::new());
        }
        let item = env
            .call_method(
                &clip,
                "getItemAt",
                "(I)Landroid/content/ClipData$Item;",
                &[JValue::Int(0)],
            )?
            .l()?;
        let text = env
            .call_method(
                &item,
                "coerceToText",
                "(Landroid/content/Context;)Ljava/lang/CharSequence;",
                &[JValue::Object(activity)],
            )?
            .l()?;
        if text.is_null() {
            return Ok(String::new());
        }
        let text = env
            .call_method(&text, "toString", "()Ljava/lang/String;", &[])?
            .l()?;
        let text = jni::objects::JString::from(text);
        Ok(env.get_string(&text)?.into())
    })
}

/// 关于页「打开受支持的链接」（#627，同基线 `AndroidHelper.openLinkVerifySettings`）：
/// Android 12 起进本应用的「默认打开」设置页，更早的系统进设置里同一页的旧入口，
/// 打不开时退到应用详情页。
pub fn open_link_verify_settings() -> Result<(), String> {
    /// `Build.VERSION_CODES.S`。
    const ANDROID_12: i32 = 31;
    with_env(|env, activity| {
        let pkg = env
            .call_method(activity, "getPackageName", "()Ljava/lang/String;", &[])?
            .l()?;
        let prefix = env.new_string("package:")?;
        let spec = env
            .call_method(
                &prefix,
                "concat",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&pkg)],
            )?
            .l()?;
        let uri = env
            .call_static_method(
                "android/net/Uri",
                "parse",
                "(Ljava/lang/String;)Landroid/net/Uri;",
                &[JValue::Object(&spec)],
            )?
            .l()?;
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        let first = if sdk >= ANDROID_12 {
            intent(env, "android.settings.APP_OPEN_BY_DEFAULT_SETTINGS", &uri)
        } else {
            intent(env, "android.intent.action.MAIN", &uri).and_then(|i| {
                let p = env.new_string("com.android.settings")?;
                let c = env.new_string(
                    "com.android.settings.applications.InstalledAppOpenByDefaultActivity",
                )?;
                env.call_method(
                    &i,
                    "setClassName",
                    "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
                    &[JValue::Object(&p), JValue::Object(&c)],
                )?;
                Ok(i)
            })
        };
        if first
            .and_then(|i| start_activity(env, activity, &i))
            .is_ok()
        {
            return Ok(());
        }
        // 基线 `catch` 之后退到应用详情页；先清掉上一次留下的 Java 异常。
        let _ = env.exception_clear();
        let fallback = intent(env, "android.settings.APPLICATION_DETAILS_SETTINGS", &uri)?;
        start_activity(env, activity, &fallback)
    })
}

fn intent<'a>(
    env: &mut JNIEnv<'a>,
    action: &str,
    uri: &JObject,
) -> jni::errors::Result<JObject<'a>> {
    let action = env.new_string(action)?;
    env.new_object(
        "android/content/Intent",
        "(Ljava/lang/String;Landroid/net/Uri;)V",
        &[JValue::Object(&action), JValue::Object(uri)],
    )
}

fn start_activity(
    env: &mut JNIEnv,
    activity: &JObject,
    intent: &JObject,
) -> jni::errors::Result<()> {
    /// `Intent.FLAG_ACTIVITY_NEW_TASK`。
    const FLAG_ACTIVITY_NEW_TASK: i32 = 0x1000_0000;
    env.call_method(
        intent,
        "setFlags",
        "(I)Landroid/content/Intent;",
        &[JValue::Int(FLAG_ACTIVITY_NEW_TASK)],
    )?;
    env.call_method(
        activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &[JValue::Object(intent)],
    )?;
    Ok(())
}

// ------------------------------------------------------------------ 平台动作（#448）

/// 调 `MainActivity` 上一个无返回值的方法。
fn call_activity(name: &str, sig: &str, args: &[JValue]) -> Result<(), String> {
    with_env(|env, activity| {
        env.call_method(activity, name, sig, args)?;
        Ok(())
    })
}

/// 系统分享面板分享一段文字。
pub fn share_text(text: &str) -> Result<(), String> {
    with_env(|env, activity| {
        let text = env.new_string(text)?;
        env.call_method(
            activity,
            "shareText",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&text)],
        )?;
        Ok(())
    })
}

/// 分享图片用的目录：`res/xml/file_paths.xml` 只把缓存目录的 `share/` 交给
/// FileProvider。
pub fn share_dir() -> Option<PathBuf> {
    cache_dir().map(|d| d.join("share"))
}

/// 系统分享面板分享一张图；`path` 必须在 [`share_dir`] 下。
pub fn share_image(path: &Path) -> Result<(), String> {
    let path = path.to_str().ok_or("路径不是 UTF-8")?.to_owned();
    with_env(|env, activity| {
        let path = env.new_string(&path)?;
        env.call_method(
            activity,
            "shareImage",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&path)],
        )?;
        Ok(())
    })
}

/// SAF 的结果回来之前存着的回调。一次只有一个：新的一次替掉旧的（旧的
/// 结果回来时找不到回调，就丢了）。
type PickDone = Box<dyn FnOnce(Option<Vec<PathBuf>>)>;
type SaveDone = Box<dyn FnOnce(SaveStatus)>;

crate::ui_local::ui_local! {
    static PICK_DONE: RefCell<Option<PickDone>> = const { RefCell::new(None) };
    static SAVE_DONE: RefCell<Option<SaveDone>> = const { RefCell::new(None) };
}

/// 「另存为」的结果。
pub enum SaveStatus {
    Saved,
    Cancelled,
    Failed(String),
}

/// 弹系统文件选择器（`ACTION_OPEN_DOCUMENT`）。选中的文件已拷进缓存目录，
/// 回调拿到的是那份拷贝的路径（保留原文件名）；取消为 `None`。回调在 Slint
/// 线程上跑。
pub fn pick_documents(
    mime_types: &[&str],
    multiple: bool,
    done: impl FnOnce(Option<Vec<PathBuf>>) + 'static,
) {
    PICK_DONE.set(Some(Box::new(done)));
    let result = with_env(|env, activity| {
        let array = env.new_object_array(
            i32::try_from(mime_types.len()).unwrap_or(0),
            "java/lang/String",
            JObject::null(),
        )?;
        for (i, mime) in mime_types.iter().enumerate() {
            let s = env.new_string(mime)?;
            env.set_object_array_element(&array, i32::try_from(i).unwrap_or(0), s)?;
        }
        env.call_method(
            activity,
            "pickDocuments",
            "([Ljava/lang/String;Z)V",
            &[
                JValue::Object(&array),
                JValue::Bool(jboolean::from(multiple)),
            ],
        )?;
        Ok(())
    });
    if let Err(e) = result {
        eprintln!("[file_dialog] 打开文件选择器失败：{e}");
        if let Some(done) = PICK_DONE.take() {
            done(None);
        }
    }
}

/// 「另存为」（`ACTION_CREATE_DOCUMENT`）：`src` 是已经写好的临时文件，用户选好
/// 位置后由 Java 那边拷过去并删掉它（取消也删）。回调在 Slint 线程上跑。
pub fn create_document(
    src: &Path,
    name: &str,
    mime_type: &str,
    done: impl FnOnce(SaveStatus) + 'static,
) {
    let Some(src) = src.to_str() else {
        done(SaveStatus::Failed("路径不是 UTF-8".to_owned()));
        return;
    };
    SAVE_DONE.set(Some(Box::new(done)));
    let result = with_env(|env, activity| {
        let src = env.new_string(src)?;
        let name = env.new_string(name)?;
        let mime = env.new_string(mime_type)?;
        env.call_method(
            activity,
            "createDocument",
            "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
            &[
                JValue::Object(&src),
                JValue::Object(&name),
                JValue::Object(&mime),
            ],
        )?;
        Ok(())
    });
    if let Err(e) = result
        && let Some(done) = SAVE_DONE.take()
    {
        done(SaveStatus::Failed(e));
    }
}

/// `MainActivity.nativePicked`：Java UI 线程或拷贝线程上调。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativePicked(
    mut env: JNIEnv,
    _activity: JObject,
    paths: JObjectArray,
) {
    let paths = (!paths.is_null()).then(|| string_array(&mut env, &paths));
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(done) = PICK_DONE.take() {
            done(paths.filter(|p| !p.is_empty()));
        }
    });
}

fn string_array(env: &mut JNIEnv, array: &JObjectArray) -> Vec<PathBuf> {
    let len = env.get_array_length(array).unwrap_or(0);
    (0..len)
        .filter_map(|i| {
            let item = env.get_object_array_element(array, i).ok()?;
            let s = JString::from(item);
            let s: String = env.get_string(&s).ok()?.into();
            Some(PathBuf::from(s))
        })
        .collect()
}

/// `MainActivity.nativeSaved`：`status` 0 存好、1 取消、2 失败（`error` 是原因）。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativeSaved(
    mut env: JNIEnv,
    _activity: JObject,
    status: i32,
    error: JString,
) {
    let status = match status {
        0 => SaveStatus::Saved,
        1 => SaveStatus::Cancelled,
        _ => {
            let error = if error.is_null() {
                String::new()
            } else {
                env.get_string(&error).map(Into::into).unwrap_or_default()
            };
            SaveStatus::Failed(error)
        }
    };
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(done) = SAVE_DONE.take() {
            done(status);
        }
    });
}

/// `ActivityInfo.SCREEN_ORIENTATION_*` 里用得到的几个。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Portrait = 1,
    SensorLandscape = 6,
    FullUser = 13,
}

pub fn set_orientation(o: Orientation) {
    if let Err(e) = call_activity("setOrientation", "(I)V", &[JValue::Int(o as i32)]) {
        eprintln!("设屏幕方向失败：{e}");
    }
}

pub fn set_system_bars_hidden(hidden: bool) {
    if let Err(e) = call_activity(
        "setSystemBarsHidden",
        "(Z)V",
        &[JValue::Bool(jboolean::from(hidden))],
    ) {
        eprintln!("切换系统栏失败：{e}");
    }
}

pub fn set_status_bar_light_icons(light: bool) {
    if let Err(e) = call_activity(
        "setStatusBarLightIcons",
        "(Z)V",
        &[JValue::Bool(jboolean::from(light))],
    ) {
        eprintln!("设状态栏图标颜色失败：{e}");
    }
}

pub fn set_keep_screen_on(on: bool) {
    if let Err(e) = call_activity(
        "setKeepScreenOn",
        "(Z)V",
        &[JValue::Bool(jboolean::from(on))],
    ) {
        eprintln!("设屏幕常亮失败：{e}");
    }
}

/// 当前亮度，0..1（播放器左侧竖滑从这里起调）。见 `MainActivity.windowBrightness`。
pub fn window_brightness() -> Option<f32> {
    with_env(|env, activity| {
        env.call_method(activity, "windowBrightness", "()F", &[])?
            .f()
    })
    .map_err(|e| eprintln!("读亮度失败：{e}"))
    .ok()
}

/// 设本应用窗口的亮度，0..1；负数恢复跟随系统。
pub fn set_window_brightness(value: f32) {
    if let Err(e) = call_activity("setWindowBrightness", "(F)V", &[JValue::Float(value)]) {
        eprintln!("设亮度失败：{e}");
    }
}

/// 系统版本与机型（问题反馈附带，#794）：`("Android 14 (SDK 34)", "Xiaomi 23127PN0CC")`。
pub fn device_info() -> Result<(String, String), String> {
    with_env(|env, _activity| {
        let release = static_string(env, "android/os/Build$VERSION", "RELEASE")?;
        let maker = static_string(env, "android/os/Build", "MANUFACTURER")?;
        let model = static_string(env, "android/os/Build", "MODEL")?;
        let sdk = env
            .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
            .i()?;
        let model = if model.to_lowercase().starts_with(&maker.to_lowercase()) {
            model
        } else {
            format!("{maker} {model}")
        };
        Ok((format!("Android {release} (SDK {sdk})"), model))
    })
}

fn static_string(env: &mut JNIEnv, class: &str, name: &str) -> jni::errors::Result<String> {
    let obj = env
        .get_static_field(class, name, "Ljava/lang/String;")?
        .l()?;
    if obj.is_null() {
        return Ok(String::new());
    }
    Ok(env.get_string(&JString::from(obj))?.into())
}

/// 屏幕最短边（dp）。
pub fn smallest_width_dp() -> Option<i32> {
    with_env(|env, activity| {
        env.call_method(activity, "smallestWidthDp", "()I", &[])?
            .i()
    })
    .ok()
}

/// 告诉 Java 现在能不能进画中画：`Some((宽, 高))` 是在播视频的尺寸。
pub fn set_pip_source(size: Option<(u32, u32)>) {
    let (w, h) = size.unwrap_or((0, 0));
    let int = |v: u32| JValue::Int(i32::try_from(v).unwrap_or(0));
    if let Err(e) = call_activity("setPipSource", "(II)V", &[int(w), int(h)]) {
        eprintln!("设画中画来源失败：{e}");
    }
}

// ------------------------------------------------------ 视频图层（ADR-017，#784）

/// 把视频 SurfaceView 挪到第 `seq` 次请求的位置（窗口物理像素 x, y, 宽, 高；
/// 宽高也是它的缓冲尺寸）。Java 那边布局完成后回 `nativeVideoLayerPlaced`。
pub fn set_video_layer(seq: u64, [x, y, w, h]: [i32; 4]) {
    let args = [
        JValue::Long(i64::try_from(seq).unwrap_or(i64::MAX)),
        JValue::Int(x),
        JValue::Int(y),
        JValue::Int(w),
        JValue::Int(h),
    ];
    if let Err(e) = call_activity("setVideoLayer", "(JIIII)V", &args) {
        eprintln!("[player] 挪视频图层失败：{e}");
    }
}

/// 播放器关了：收起视频 SurfaceView（表面随之销毁）。
pub fn hide_video_layer() {
    if let Err(e) = call_activity("hideVideoLayer", "()V", &[]) {
        eprintln!("[player] 收视频图层失败：{e}");
    }
}

/// `MainActivity` 视频 SurfaceView 的 `surfaceCreated`（Java UI 线程）。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativeVideoSurfaceCreated(
    env: JNIEnv,
    _activity: JObject,
    surface: JObject,
) {
    // SAFETY: env 与 surface 是这次 JNI 调用传进来的；窗口的所有权随即交出。
    unsafe {
        let window =
            crate::player::window_from_surface(env.get_raw().cast(), surface.as_raw().cast());
        crate::player::surface_created(window);
    }
}

/// `surfaceDestroyed`（Java UI 线程）：等渲染线程放掉表面才返回。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativeVideoSurfaceDestroyed(
    _env: JNIEnv,
    _activity: JObject,
) {
    crate::player::surface_destroyed();
}

/// SurfaceView 已挪到第 `seq` 次请求的位置（Java UI 线程）。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativeVideoLayerPlaced(
    _env: JNIEnv,
    _activity: JObject,
    seq: jni::sys::jlong,
) {
    crate::player::layer_placed(u64::try_from(seq).unwrap_or(0));
}

/// 启动时带进来的链接（只给一次）。
pub fn take_launch_url() -> Option<String> {
    with_env(|env, activity| {
        let url = env
            .call_method(activity, "takeLaunchUrl", "()Ljava/lang/String;", &[])?
            .l()?;
        if url.is_null() {
            return Ok(None);
        }
        Ok(Some(env.get_string(&JString::from(url))?.into()))
    })
    .ok()
    .flatten()
}

/// `MainActivity.nativeOpenUrl`：应用已在跑时从别处点进来的链接。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativeOpenUrl(
    mut env: JNIEnv,
    _activity: JObject,
    url: JString,
) {
    let Ok(url) = env.get_string(&url).map(String::from) else {
        return;
    };
    let _ = slint::invoke_from_event_loop(move || crate::link::push_from_url(&url));
}

// ---------------------------------------------------------- 前后台与画中画

/// 接下来那次 `Pause` 是进画中画（`onUserLeaveHint` 里先报过来）。
static PIP_ENTERING: AtomicBool = AtomicBool::new(false);
/// 进画中画时那次 `Pause` 没让播放器进后台，等 `Stop`（小窗被关掉）再补。
static BACKGROUND_DEFERRED: AtomicBool = AtomicBool::new(false);

/// 生命周期事件（UI 线程上、交给 Slint 之前调）。
///
/// - `Pause`：平常就是进后台，播放器要赶在表面销毁前关掉视频轨（ADR-004）；
///   进画中画时画面还在，不能关。
/// - `Stop`：画中画小窗被关掉时走到这里，补上那次进后台。
/// - `Resume`：回前台（含从画中画放大回来）。
pub fn on_lifecycle(event: &slint::android::android_activity::MainEvent<'_>) {
    use slint::android::android_activity::MainEvent;
    match event {
        MainEvent::Pause => {
            // 动图（#725）不随画中画推迟：画中画里只剩视频画面，界面上的动图看不见。
            crate::media_animation::set_foreground(false);
            if PIP_ENTERING.swap(false, Ordering::AcqRel) {
                BACKGROUND_DEFERRED.store(true, Ordering::Release);
            } else {
                crate::player::set_background(true);
            }
        }
        MainEvent::Stop => {
            if BACKGROUND_DEFERRED.swap(false, Ordering::AcqRel) {
                crate::player::set_background(true);
            }
        }
        MainEvent::Resume { .. } => {
            BACKGROUND_DEFERRED.store(false, Ordering::Release);
            crate::player::set_background(false);
            crate::media_animation::set_foreground(true);
        }
        _ => {}
    }
}

/// `MainActivity.nativePipEntering`：Java UI 线程上、`enterPictureInPictureMode` 之前。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativePipEntering(
    _env: JNIEnv,
    _activity: JObject,
) {
    PIP_ENTERING.store(true, Ordering::Release);
    let _ = slint::invoke_from_event_loop(|| crate::player::set_pip(true));
}

/// 系统媒体音量，0..1（#757 第 8 项）。
pub fn system_volume() -> Option<f32> {
    with_env(|env, activity| env.call_method(activity, "systemVolume", "()F", &[])?.f())
        .inspect_err(|e| eprintln!("取系统音量失败：{e}"))
        .ok()
}

pub fn set_system_volume(volume: f32) {
    if let Err(e) = call_activity("setSystemVolume", "(F)V", &[JValue::Float(volume)]) {
        eprintln!("设系统音量失败：{e}");
    }
}

/// `MainActivity.nativeSystemVolumeChanged`：音量键或别处改了媒体音量。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativeSystemVolumeChanged(
    _env: JNIEnv,
    _activity: JObject,
    volume: jni::sys::jfloat,
) {
    let _ = slint::invoke_from_event_loop(move || crate::player::system_volume_changed(volume));
}

/// `MainActivity.nativePipChanged`：进出画中画（含进入失败）。
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "system" fn Java_io_github_kakacat_kilikili_MainActivity_nativePipChanged(
    _env: JNIEnv,
    _activity: JObject,
    in_pip: jboolean,
) {
    let in_pip = in_pip != 0;
    if !in_pip {
        PIP_ENTERING.store(false, Ordering::Release);
    }
    let _ = slint::invoke_from_event_loop(move || crate::player::set_pip(in_pip));
}

// ---------------------------------------------------------- 插帧的平台读数（#219）

crate::ui_local::ui_local! {
    /// 取当前的 native window（向系统请求帧率要它）。窗口随表面重建而换，
    /// 每次用时现取。
    static APP: RefCell<Option<AndroidApp>> = const { RefCell::new(None) };
    /// 上一次请求过的（窗口, 帧率），没变就不再调系统。
    static REQUESTED: std::cell::Cell<Option<(usize, u32)>> = const { std::cell::Cell::new(None) };
}

pub use frame_rate::{display_refresh_hz, request_frame_rate, thermal_status};

/// 刷新率请求、刷新率回调与温控。三组 NDK 函数都是 API 30 才有，而应用的
/// minSdk 是 24，所以运行期从 `libandroid.so` 里找，缺了就当没有：插帧退回
/// 按 vsync 间隔测刷新率、没有温控读数（由 `spikes/slint-mpv` 的
/// `interp_android.rs` 收来，Adreno 610 上验过）。
pub mod frame_rate {
    use std::ffi::c_void;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

    type SetFrameRate = unsafe extern "C" fn(*mut c_void, f32, i8) -> i32;
    type GetChoreographer = unsafe extern "C" fn() -> *mut c_void;
    type RefreshCallback = unsafe extern "C" fn(i64, *mut c_void);
    type RegisterRefresh = unsafe extern "C" fn(*mut c_void, RefreshCallback, *mut c_void);
    type AcquireThermal = unsafe extern "C" fn() -> *mut c_void;
    type ThermalStatus = unsafe extern "C" fn(*mut c_void) -> i32;

    /// `ANATIVEWINDOW_FRAME_RATE_COMPATIBILITY_FIXED_SOURCE`：内容就是这个
    /// 帧率，系统挑一个整数倍的模式（45 → 90 Hz）。视频该用它而不是 DEFAULT。
    const FIXED_SOURCE: i8 = 1;

    struct Ndk {
        set_frame_rate: Option<SetFrameRate>,
        get_choreographer: Option<GetChoreographer>,
        register_refresh: Option<RegisterRefresh>,
        thermal_status: Option<ThermalStatus>,
        /// `AThermalManager*`，进程内一直用这一个。
        thermal_mgr: usize,
    }

    /// 刷新率回调写进来的显示周期（纳秒），0 = 还没收到。
    static PERIOD_NS: AtomicI64 = AtomicI64::new(0);
    static REGISTERED: AtomicBool = AtomicBool::new(false);

    #[allow(unsafe_code)]
    fn ndk() -> Option<&'static Ndk> {
        static NDK: OnceLock<Option<Ndk>> = OnceLock::new();
        NDK.get_or_init(|| {
            // SAFETY: libandroid.so 是系统库，进程里本来就加载着；Library 泄漏，
            // 下面取出的函数指针在进程存活期间有效。
            let lib = unsafe { libloading::Library::new("libandroid.so") }.ok()?;
            let lib: &'static libloading::Library = Box::leak(Box::new(lib));
            // SAFETY: 符号签名按 NDK 头文件（native_window.h、choreographer.h、
            // thermal.h）声明。
            unsafe {
                macro_rules! sym {
                    ($ty:ty, $name:literal) => {
                        lib.get::<$ty>(concat!($name, "\0").as_bytes())
                            .ok()
                            .map(|s| *s)
                    };
                }
                let thermal_mgr = sym!(AcquireThermal, "AThermal_acquireManager")
                    .map_or(0, |acquire| acquire() as usize);
                Some(Ndk {
                    set_frame_rate: sym!(SetFrameRate, "ANativeWindow_setFrameRate"),
                    get_choreographer: sym!(GetChoreographer, "AChoreographer_getInstance"),
                    register_refresh: sym!(
                        RegisterRefresh,
                        "AChoreographer_registerRefreshRateCallback"
                    ),
                    thermal_status: sym!(ThermalStatus, "AThermal_getCurrentThermalStatus"),
                    thermal_mgr,
                })
            }
        })
        .as_ref()
    }

    #[allow(unsafe_code)]
    unsafe extern "C" fn on_refresh(period_ns: i64, _data: *mut c_void) {
        PERIOD_NS.store(period_ns, Ordering::Release);
    }

    /// 刷新率回调要挂在有 looper 的线程上：Slint 的事件循环线程就是，
    /// 插帧的定时器正跑在这条线程上，所以第一次被问到刷新率时再注册。
    #[allow(unsafe_code)]
    fn ensure_refresh_callback() {
        if REGISTERED.swap(true, Ordering::AcqRel) {
            return;
        }
        let Some(ndk) = ndk() else { return };
        let (Some(get), Some(register)) = (ndk.get_choreographer, ndk.register_refresh) else {
            eprintln!("[player] 没有 AChoreographer_registerRefreshRateCallback（API < 30）");
            return;
        };
        // SAFETY: 在 looper 线程上调用；回调只写一个静态原子量，不需要数据指针。
        unsafe {
            let choreographer = get();
            if choreographer.is_null() {
                eprintln!("[player] AChoreographer_getInstance 为空（当前线程没有 looper）");
                return;
            }
            register(choreographer, on_refresh, std::ptr::null_mut());
        }
    }

    /// 系统报告的显示刷新率。API < 30 或回调还没来时为 `None`。
    pub fn display_refresh_hz() -> Option<f32> {
        ensure_refresh_callback();
        let ns = PERIOD_NS.load(Ordering::Acquire);
        (ns > 0).then(|| (1e9 / ns as f64) as f32)
    }

    /// `AThermal_getCurrentThermalStatus` 的原始返回值（换算在
    /// `player_interp::Thermal::from_android_status`）。
    #[allow(unsafe_code)]
    pub fn thermal_status() -> Option<i32> {
        let ndk = ndk()?;
        let status = ndk.thermal_status?;
        if ndk.thermal_mgr == 0 {
            return None;
        }
        // SAFETY: thermal_mgr 由 AThermal_acquireManager 给出，进程内一直有效。
        Some(unsafe { status(ndk.thermal_mgr as *mut c_void) })
    }

    /// 请求内容帧率；`None` 撤销请求（传 0），交还系统默认策略。窗口与帧率
    /// 都没变时不再调系统；表面重建换了窗口时自动重发。
    #[allow(unsafe_code)]
    pub fn request_frame_rate(fps: Option<f32>) {
        ensure_refresh_callback();
        let Some(set) = ndk().and_then(|n| n.set_frame_rate) else {
            return;
        };
        let Some(window) = super::APP.with_borrow(|app| app.as_ref()?.native_window()) else {
            // 没有表面（后台）：下次有了再发。
            super::REQUESTED.with(|r| r.set(None));
            return;
        };
        let rate = fps.unwrap_or(0.0);
        let key = (window.ptr().as_ptr() as usize, rate.to_bits());
        if super::REQUESTED.with(std::cell::Cell::get) == Some(key) {
            return;
        }
        super::REQUESTED.with(|r| r.set(Some(key)));
        // SAFETY: window 在这次调用期间被 NativeWindow 持有引用。
        let code = unsafe { set(window.ptr().as_ptr().cast(), rate, FIXED_SOURCE) };
        eprintln!("[player] ANativeWindow_setFrameRate({rate}, FIXED_SOURCE) = {code}");
    }
}

/// 把 fd 1 / 2 接到一根管道上，另起线程按行写进 logcat。
fn redirect_stdio() {
    use std::io::BufRead;
    use std::os::fd::FromRawFd;

    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn __android_log_write(
            prio: i32,
            tag: *const std::ffi::c_char,
            text: *const std::ffi::c_char,
        ) -> i32;
    }
    const ANDROID_LOG_INFO: i32 = 4;

    let mut fds = [0; 2];
    // SAFETY: 标准 POSIX 调用，参数是本函数里的局部数组与已知的 fd。
    #[allow(unsafe_code)]
    let reader = unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 {
            return;
        }
        libc::dup2(fds[1], 1);
        libc::dup2(fds[1], 2);
        libc::close(fds[1]);
        std::fs::File::from_raw_fd(fds[0])
    };
    let _ = std::thread::Builder::new()
        .name("kk-logcat".into())
        .spawn(move || {
            let tag = c"KiliKili";
            for line in std::io::BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                let Ok(text) = std::ffi::CString::new(line) else {
                    continue;
                };
                // SAFETY: 两个参数都是以 NUL 结尾的有效 C 字符串。
                #[allow(unsafe_code)]
                unsafe {
                    __android_log_write(ANDROID_LOG_INFO, tag.as_ptr(), text.as_ptr());
                }
            }
        });
}

/// 极验网页（#410）。
///
/// NativeActivity 独占整个 Window 的 Surface，往它的内容视图里塞 WebView 会被
/// Slint 的画面盖住（#410 探针实测）。所以和探针一样：另开一个同进程的
/// `WryActivity`，Wry 在它的 Java UI 线程里建 WebView，关掉后回到 Slint。
///
/// 线程：`open` / `close` 在 Slint 线程调；`setup` / `dispose` 是 Java UI 线程上
/// 的 JNI 回调；IPC 从 WebView 的 Java Bridge 线程到达。结果一律经
/// `slint::invoke_from_event_loop` 交回 Slint 线程，由 `geetest_webview.rs`
/// 按对话框 id 认领，旧页面的消息不会串进新流程。
#[cfg(feature = "webview")]
pub mod webview {
    use std::cell::RefCell;
    use std::ptr::NonNull;
    use std::sync::Mutex;

    use jni::JNIEnv;
    use jni::objects::{GlobalRef, JObject};
    use raw_window_handle::{
        AndroidNdkWindowHandle, HandleError, HasWindowHandle, RawWindowHandle, WindowHandle,
    };
    use wry::{WebView, WebViewBuilder, WebViewExtAndroid};

    /// 等 `WryActivity` 起来后要加载的页面。
    struct Page {
        id: u64,
        html: String,
    }

    static PENDING: Mutex<Option<Page>> = Mutex::new(None);
    /// 当前 WebView 所属的对话框 id 与把闭包投到 Java UI 线程的句柄。
    static HANDLE: Mutex<Option<(u64, wry::JniHandle)>> = Mutex::new(None);

    crate::ui_local::ui_local! {
        // 只在 Java UI 线程上有值。
        static VIEW: RefCell<Option<WebView>> = const { RefCell::new(None) };
    }

    /// Wry 0.58 的 Android 实现把 `AndroidNdkWindowHandle` 的指针字段当
    /// WindowManager 的 jobject 用，而不是 ANativeWindow（探针实测）。
    /// 升级 Wry 时必须重查这一点。
    struct Manager(GlobalRef);

    impl HasWindowHandle for Manager {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let pointer =
                NonNull::new(self.0.as_obj().as_raw().cast()).ok_or(HandleError::Unavailable)?;
            // SAFETY: GlobalRef 保证 jobject 活过 `build`；Wry 只在 build 内使用它。
            #[allow(unsafe_code)]
            Ok(unsafe {
                WindowHandle::borrow_raw(RawWindowHandle::AndroidNdk(AndroidNdkWindowHandle::new(
                    pointer,
                )))
            })
        }
    }

    pub fn open(id: u64, html: String) -> Result<(), String> {
        if let Ok(mut pending) = PENDING.lock() {
            *pending = Some(Page { id, html });
        }
        super::with_env(|env, activity| {
            env.call_method(activity, "openWebView", "()V", &[])?;
            Ok(())
        })
    }

    /// 关掉 id 对应的页面；页面已经换成别的或已关闭时什么也不做。
    pub fn close(id: u64) {
        if let Ok(mut pending) = PENDING.lock()
            && pending.as_ref().is_some_and(|p| p.id == id)
        {
            *pending = None;
        }
        let Ok(handle) = HANDLE.lock() else { return };
        if let Some((current, handle)) = handle.as_ref()
            && *current == id
        {
            handle.exec(|env, activity, _webview| {
                VIEW.take();
                let _ = env.call_method(activity, "finish", "()V", &[]);
            });
        }
    }

    const PACKAGE: &str = "io/github/kakacat/kilikili";

    /// `WryActivity.onCreate`。
    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_kakacat_kilikili_WryActivity_setup(
        mut env: JNIEnv,
        activity: JObject,
    ) {
        let page = PENDING.lock().ok().and_then(|mut p| p.take());
        let Some(page) = page else {
            // 页面在 Activity 起来之前就被取消了。
            let _ = env.call_method(&activity, "finish", "()V", &[]);
            return;
        };
        if let Err(e) = build(&mut env, &activity, page) {
            eprintln!("[geetest] 创建 WebView 失败：{e}");
            let _ = env.call_method(&activity, "finish", "()V", &[]);
        }
    }

    fn build(env: &mut JNIEnv, activity: &JObject, page: Page) -> Result<(), String> {
        let manager = env
            .call_method(
                activity,
                "getWindowManager",
                "()Landroid/view/WindowManager;",
                &[],
            )
            .and_then(|m| m.l())
            .and_then(|m| env.new_global_ref(m))
            .map_err(|e| e.to_string())?;
        let global = env.new_global_ref(activity).map_err(|e| e.to_string())?;
        let looper = ndk::looper::ThreadLooper::for_thread().ok_or("当前线程没有 Looper")?;
        // SAFETY: 在 Activity 的 onCreate（Java UI 线程）里调用，满足 Wry 的要求。
        #[allow(unsafe_code)]
        unsafe {
            // `android_setup` 要一个拿所有权的 JNIEnv；这个回调的 env 只在本次
            // 调用内有效，复制出来的 env 也不会越过本次调用。
            let owned = env.unsafe_clone();
            wry::android_setup(PACKAGE, owned, &looper, global);
        }
        let id = page.id;
        let view = WebViewBuilder::new()
            .with_html(page.html)
            .with_user_agent(crate::geetest::MOBILE_UA)
            .with_ipc_handler(move |request| {
                let body = request.body().clone();
                let _ = slint::invoke_from_event_loop(move || crate::geetest::deliver(id, &body));
            })
            .build(&Manager(manager))
            .map_err(|e| e.to_string())?;
        if let Ok(mut handle) = HANDLE.lock() {
            *handle = Some((id, view.handle()));
        }
        VIEW.set(Some(view));
        Ok(())
    }

    /// `WryActivity.onDestroy`：返回键、`finish()` 或系统回收都会走到这里。
    #[allow(unsafe_code)]
    #[unsafe(no_mangle)]
    extern "system" fn Java_io_github_kakacat_kilikili_WryActivity_dispose(
        _env: JNIEnv,
        _activity: JObject,
    ) {
        VIEW.take();
        let closed = HANDLE.lock().ok().and_then(|mut h| h.take());
        if let Some((id, _)) = closed {
            let _ = slint::invoke_from_event_loop(move || crate::geetest::dismissed(id));
        }
    }

    // Wry 的宏导出 RustWebView 等类要的 JNI 符号；Tao 的 Activity 回调用不上，
    // Activity 由 Slint（NativeActivity）和上面两个回调管。
    #[allow(dead_code, unsafe_code)]
    fn bindings() {
        wry::android_binding!(io_github_kakacat, kilikili);
    }
}
