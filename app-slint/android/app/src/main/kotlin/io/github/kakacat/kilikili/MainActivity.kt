package io.github.kakacat.kilikili

import android.app.NativeActivity
import android.app.PictureInPictureParams
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.database.ContentObserver
import android.graphics.PixelFormat
import android.media.AudioManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.provider.Settings
import android.util.Log
import android.util.Rational
import android.view.Choreographer
import android.view.Gravity
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.View
import android.view.ViewGroup
import android.view.ViewTreeObserver
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.WindowManager
import android.widget.FrameLayout
import androidx.core.content.FileProvider
import java.io.File

// Slint 的 android-activity 后端接管这个 Activity 的 Surface 与输入（#448）。
// 这里只放 Rust 经 JNI 调过来的平台动作，以及把系统回调转回 Rust 的几个
// `native*`（实现在 `app-slint/src/android_host.rs`）。
//
// 线程：Rust 在 Slint 线程上调这里的方法，凡是碰 Window、起 Activity 的都
// `runOnUiThread`；`native*` 可以在任意线程调，Rust 那边会转回 Slint 线程。
// Slint 线程绝不能等 Java UI 线程：android-activity 在 onPause 等生命周期里会
// 反过来等 Slint 线程，两边互等就卡死。所以文件选择、保存都是「发起 → 回调」。
class MainActivity : NativeActivity() {
    companion object {
        // NativeActivity 自己 dlopen 了这个库，但 `external fun` 要经
        // System.loadLibrary 登记过才找得到（同 WryActivity）。
        init { System.loadLibrary("kilikili_slint") }

        private const val TAG = "KiliKili"
        private const val REQUEST_PICK = 4481
        private const val REQUEST_SAVE = 4482
    }

    private external fun nativePicked(paths: Array<String>?)
    private external fun nativeSaved(status: Int, error: String?)
    private external fun nativePipEntering()
    private external fun nativePipChanged(inPip: Boolean)
    private external fun nativeOpenUrl(url: String)
    private external fun nativeSystemVolumeChanged(volume: Float)
    private external fun nativeVideoSurfaceCreated(surface: android.view.Surface)
    private external fun nativeVideoSurfaceDestroyed()
    private external fun nativeVideoLayerPlaced(seq: Long)

    // ---------------------------------------------------------------- 系统音量（#757 第 8 项）
    //
    // 播放器的音量条与手势调的是媒体音量（STREAM_MUSIC），同基线（v0.1.0）的
    // FlutterVolumeController；不弹系统音量条（flags 0，基线 `showSystemUI(false)`）。
    // 用户按音量键或在别处改了，经 ContentObserver 回给 Rust 刷新音量条。

    private val audio by lazy { getSystemService(AUDIO_SERVICE) as AudioManager }

    private val volumeObserver = object : ContentObserver(Handler(Looper.getMainLooper())) {
        override fun onChange(selfChange: Boolean) {
            nativeSystemVolumeChanged(systemVolume())
        }
    }

    /// 0..1。
    fun systemVolume(): Float {
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        return if (max > 0) audio.getStreamVolume(AudioManager.STREAM_MUSIC).toFloat() / max else 0f
    }

    fun setSystemVolume(volume: Float) {
        val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)
        val index = Math.round(volume.coerceIn(0f, 1f) * max)
        try {
            audio.setStreamVolume(AudioManager.STREAM_MUSIC, index, 0)
        } catch (e: SecurityException) {
            // 勿扰模式下调到 0 / 从 0 调起来可能被拒。
            Log.w(TAG, "设系统音量失败：$e")
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // 视频图层（ADR-017，#784）：视频画在窗口**下方**的 SurfaceView 上，Slint 在
        // 播放区挖一个透明的洞。NativeActivity 默认把窗口设成 RGB_565，没有 alpha，
        // 洞透不出东西。只在 API 26 起改：更早的机器没有 AHardwareBuffer，Rust 那边
        // 整段走「回调内」（`player/egl_android.rs`），窗口保持不透明。
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            window.setFormat(PixelFormat.TRANSLUCENT)
        }
        // 窗口铺进刘海那一侧（#813）。默认模式下横屏时系统不让窗口进刘海所在的
        // 短边，全屏播放左边就空出一条刘海宽的黑边；而 Slint 报的安全区照样带着
        // 刘海那一份，页面又往里缩一次，等于空两条。铺进去之后让不让刘海只由
        // 安全区决定：页面照常缩进，全屏时画面铺满、控制层缩进（`player.slint`）。
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        contentResolver.registerContentObserver(Settings.System.CONTENT_URI, true, volumeObserver)
    }

    override fun onDestroy() {
        contentResolver.unregisterContentObserver(volumeObserver)
        super.onDestroy()
    }

    // 极验（#410）：Rust 在 Slint 线程调，Activity 切换必须回到 Java UI 线程。
    fun openWebView() {
        runOnUiThread { startActivity(Intent(this, WryActivity::class.java)) }
    }

    // ---------------------------------------------------------------- 分享

    fun shareText(text: String) {
        runOnUiThread {
            startChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text))
        }
    }

    /// `path` 在缓存目录的 `share/` 下（`res/xml/file_paths.xml`），经 FileProvider 交出去。
    fun shareImage(path: String) {
        runOnUiThread {
            val uri = try {
                FileProvider.getUriForFile(this, "$packageName.fileprovider", File(path))
            } catch (e: IllegalArgumentException) {
                Log.w(TAG, "分享图片失败：$e")
                return@runOnUiThread
            }
            startChooser(
                Intent(Intent.ACTION_SEND)
                    .setType("image/png")
                    .putExtra(Intent.EXTRA_STREAM, uri)
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION),
            )
        }
    }

    private fun startChooser(send: Intent) {
        try {
            startActivity(Intent.createChooser(send, null))
        } catch (e: ActivityNotFoundException) {
            Log.w(TAG, "没有可分享的应用：$e")
        }
    }

    // ------------------------------------------------------------ 文件选择（SAF）

    fun pickDocuments(mimeTypes: Array<String>, multiple: Boolean) {
        runOnUiThread {
            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(if (mimeTypes.size == 1) mimeTypes[0] else "*/*")
                .putExtra(Intent.EXTRA_ALLOW_MULTIPLE, multiple)
            if (mimeTypes.size > 1) intent.putExtra(Intent.EXTRA_MIME_TYPES, mimeTypes)
            try {
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQUEST_PICK)
            } catch (e: ActivityNotFoundException) {
                Log.w(TAG, "没有文件选择器：$e")
                nativePicked(null)
            }
        }
    }

    /// 等用户选「另存为」位置的临时文件（Rust 已写好），选好后拷过去并删掉。
    private var pendingSave: String? = null

    fun createDocument(src: String, name: String, mimeType: String) {
        runOnUiThread {
            pendingSave?.let { File(it).delete() }
            pendingSave = src
            val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
                .addCategory(Intent.CATEGORY_OPENABLE)
                .setType(mimeType)
                .putExtra(Intent.EXTRA_TITLE, name)
            try {
                @Suppress("DEPRECATION")
                startActivityForResult(intent, REQUEST_SAVE)
            } catch (e: ActivityNotFoundException) {
                pendingSave = null
                File(src).delete()
                nativeSaved(2, "没有可用的文件管理器")
            }
        }
    }

    // NativeActivity 不是 ComponentActivity，没有 Activity Result API。
    @Deprecated("Deprecated in Java")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            REQUEST_PICK -> {
                val uris = if (resultCode == RESULT_OK) pickedUris(data) else emptyList()
                if (uris.isEmpty()) {
                    nativePicked(null)
                    return
                }
                // 拷贝可能很慢（网盘里的文件），不占 UI 线程。
                Thread { nativePicked(copyToCache(uris)) }.start()
            }
            REQUEST_SAVE -> {
                val src = pendingSave ?: return
                pendingSave = null
                val uri = data?.data
                if (resultCode != RESULT_OK || uri == null) {
                    File(src).delete()
                    nativeSaved(1, null)
                    return
                }
                Thread {
                    val error = try {
                        val out = contentResolver.openOutputStream(uri, "wt")
                            ?: throw java.io.IOException("打不开目标文件")
                        out.use { o -> File(src).inputStream().use { it.copyTo(o) } }
                        null
                    } catch (e: Exception) {
                        e.message ?: e.toString()
                    } finally {
                        File(src).delete()
                    }
                    nativeSaved(if (error == null) 0 else 2, error)
                }.start()
            }
        }
    }

    private fun pickedUris(data: Intent?): List<Uri> {
        data ?: return emptyList()
        val clip = data.clipData
        if (clip != null) return (0 until clip.itemCount).map { clip.getItemAt(it).uri }
        return listOfNotNull(data.data)
    }

    /// 拷进缓存目录的 `picked/<时间>/`，保留原文件名（调用方按扩展名判断类型）。
    /// 一个都没拷成就当作取消。
    private fun copyToCache(uris: List<Uri>): Array<String>? {
        val dir = File(cacheDir, "picked/${System.currentTimeMillis()}")
        dir.mkdirs()
        val paths = uris.mapIndexedNotNull { i, uri ->
            try {
                val name = displayName(uri)?.replace('/', '_') ?: "file$i"
                var target = File(dir, name)
                if (target.exists()) target = File(dir, "${i}_$name")
                val input = contentResolver.openInputStream(uri) ?: return@mapIndexedNotNull null
                input.use { i -> target.outputStream().use { i.copyTo(it) } }
                target.absolutePath
            } catch (e: Exception) {
                Log.w(TAG, "读取所选文件失败：$e")
                null
            }
        }
        return paths.takeIf { it.isNotEmpty() }?.toTypedArray()
    }

    private fun displayName(uri: Uri): String? =
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }

    // -------------------------------------------------- 方向、全屏与常亮

    /// `orientation` 是 `ActivityInfo.SCREEN_ORIENTATION_*`（Rust 侧按数值传）。
    fun setOrientation(orientation: Int) {
        runOnUiThread { requestedOrientation = orientation }
    }

    // 状态栏图标是否用深色（底下是浅色）。旧系统的 `systemUiVisibility` 是一整个
    // 位掩码，全屏切换时要带上它，否则一进出全屏图标颜色就被冲掉。
    private var lightStatusBar = false

    /// 状态栏图标深浅（#757 第 34 项）：`light` 为真时用浅色图标（底下是深色，
    /// 如详情页接着播放器的黑条），否则深色图标。Manifest 主题是深色 Material，
    /// 不设时图标恒为白色，浅色主题下就看不见了。
    fun setStatusBarLightIcons(light: Boolean) {
        runOnUiThread {
            lightStatusBar = !light
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val controller = window.insetsController ?: return@runOnUiThread
                controller.setSystemBarsAppearance(
                    if (lightStatusBar) WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS else 0,
                    WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS,
                )
            } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                @Suppress("DEPRECATION")
                val flags = window.decorView.systemUiVisibility
                @Suppress("DEPRECATION")
                window.decorView.systemUiVisibility = if (lightStatusBar) {
                    flags or View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
                } else {
                    flags and View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR.inv()
                }
            }
        }
    }

    @Suppress("DEPRECATION")
    private fun lightStatusBarFlag(): Int =
        if (lightStatusBar && Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR
        } else {
            0
        }

    /// 播放器全屏时藏起状态栏与导航条（基线 `SystemUiMode.immersiveSticky`），
    /// 从屏幕边缘滑一下临时露出。
    fun setSystemBarsHidden(hidden: Boolean) {
        runOnUiThread {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val controller = window.insetsController ?: return@runOnUiThread
                if (hidden) {
                    controller.systemBarsBehavior =
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    controller.hide(WindowInsets.Type.systemBars())
                } else {
                    controller.show(WindowInsets.Type.systemBars())
                }
            } else {
                @Suppress("DEPRECATION")
                window.decorView.systemUiVisibility = if (hidden) {
                    View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or
                        View.SYSTEM_UI_FLAG_FULLSCREEN or
                        View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                        View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                        View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                        View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                } else {
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE or lightStatusBarFlag()
                }
            }
        }
    }

    fun setKeepScreenOn(on: Boolean) {
        runOnUiThread {
            if (on) {
                window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            } else {
                window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
        }
    }

    // ------------------------------------------------------------ 亮度

    /// 当前亮度（0..1）：本窗口设过就用窗口的，否则按系统亮度换算（播放器左侧竖滑
    /// 从这里起调）。系统亮度的上限各厂商不同（常见 255，也有 2047 / 4095），
    /// 读不到上限时按 255 算，同基线用的 screen_brightness 插件。
    fun windowBrightness(): Float {
        val own = window.attributes.screenBrightness
        if (own >= 0f) return own
        return try {
            val raw = Settings.System.getInt(contentResolver, Settings.System.SCREEN_BRIGHTNESS)
            (raw.toFloat() / maxSystemBrightness()).coerceIn(0f, 1f)
        } catch (e: Exception) {
            0.5f
        }
    }

    private fun maxSystemBrightness(): Float = try {
        val power = getSystemService(POWER_SERVICE)
        val max = power.javaClass.getMethod("getMaximumScreenBrightnessSetting").invoke(power) as Int
        if (max > 0) max.toFloat() else 255f
    } catch (e: Exception) {
        255f
    }

    /// 只改本应用窗口的亮度（不动系统设置、不要 WRITE_SETTINGS 权限），同基线
    /// `setApplicationScreenBrightness`。传负数恢复跟随系统。
    fun setWindowBrightness(value: Float) {
        runOnUiThread {
            val attrs = window.attributes
            attrs.screenBrightness =
                if (value < 0f) WindowManager.LayoutParams.BRIGHTNESS_OVERRIDE_NONE
                else value.coerceIn(0.01f, 1f)
            window.attributes = attrs
        }
    }

    /// 最短边（dp）：宿主按基线「≥ 600 算平板」定几项设置的默认值。
    fun smallestWidthDp(): Int = resources.configuration.smallestScreenWidthDp

    // ------------------------------------------------------------ 画中画

    /// 在播视频的宽高比；`null` 表示现在不该进画中画（没在播，或没开「后台画中画」）。
    @Volatile private var pipAspect: Rational? = null

    fun setPipSource(width: Int, height: Int) {
        runOnUiThread {
            val aspect = if (width > 0 && height > 0) clampAspect(width, height) else null
            pipAspect = aspect
            if (aspect != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                setPictureInPictureParams(PictureInPictureParams.Builder().setAspectRatio(aspect).build())
            }
        }
    }

    /// 系统只收 1:2.39 到 2.39:1 之间的比例，超出会抛异常。
    private fun clampAspect(width: Int, height: Int): Rational {
        val ratio = width.toDouble() / height
        return when {
            ratio > 2.39 -> Rational(239, 100)
            ratio < 1 / 2.39 -> Rational(100, 239)
            else -> Rational(width, height)
        }
    }

    // 按 Home、切到别的应用时进画中画（基线 `autoPiP`）；返回键、来电不走这里。
    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        val aspect = pipAspect ?: return
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        if (!packageManager.hasSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
        // 先告诉 Rust：接下来的 onPause 是进画中画，不是退后台（别关视频轨）。
        nativePipEntering()
        val entered = try {
            enterPictureInPictureMode(PictureInPictureParams.Builder().setAspectRatio(aspect).build())
        } catch (e: IllegalStateException) {
            Log.w(TAG, "进画中画失败：$e")
            false
        }
        if (!entered) nativePipChanged(false)
    }

    override fun onPictureInPictureModeChanged(inPip: Boolean, config: Configuration) {
        super.onPictureInPictureModeChanged(inPip, config)
        nativePipChanged(inPip)
    }

    // ------------------------------------------------------------ 视频图层（ADR-017，#784）
    //
    // 一个 SurfaceView 加在 DecorView 上（不用 addContentView：那的原点是内容区，
    // spike 实测下移 160 px，与 Slint 报的窗口物理像素对不上）。框架把它的表面放在
    // 窗口缓冲层的相对下方，Rust 的渲染线程拿它的 Surface 建 EGL 表面画视频。
    // 走不通、别再试的两条挂法记在 `docs/m0/spikes/2026-12-10-render-layer-spike.md`。

    private var videoView: SurfaceView? = null

    private val videoCallback = object : SurfaceHolder.Callback {
        override fun surfaceCreated(holder: SurfaceHolder) {
            nativeVideoSurfaceCreated(holder.surface)
        }

        override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) {}

        // 返回之后就不许再往这个表面画：Rust 那边等渲染线程放手（最多 500 ms）才返回。
        override fun surfaceDestroyed(holder: SurfaceHolder) {
            nativeVideoSurfaceDestroyed()
        }
    }

    /// Rust 在 Slint 线程上调：把视频 SurfaceView 挪到 (x, y, w, h)（窗口物理像素），
    /// 缓冲尺寸也是 w × h。挪好之后回 `nativeVideoLayerPlaced(seq)`。
    fun setVideoLayer(seq: Long, x: Int, y: Int, w: Int, h: Int) {
        runOnUiThread {
            val params = FrameLayout.LayoutParams(w, h, Gravity.TOP or Gravity.START).apply {
                leftMargin = x
                topMargin = y
            }
            val view = videoView ?: SurfaceView(this).also {
                it.holder.setFormat(PixelFormat.OPAQUE)
                it.holder.addCallback(videoCallback)
                // 下标 0：排在 DecorView 其余子视图之前，不挡 NativeActivity 自己的视图。
                (window.decorView as ViewGroup).addView(it, 0, params)
                videoView = it
            }
            view.layoutParams = params
            view.holder.setFixedSize(w, h)
            view.visibility = View.VISIBLE
            notifyPlaced(view, seq)
        }
    }

    /// 播放器关了：收起来（表面随之销毁）。
    fun hideVideoLayer() {
        runOnUiThread { videoView?.visibility = View.GONE }
    }

    // SurfaceView 在下一次布局 / 预绘制时才把新位置交给系统合成器；等那之后再过
    // 一帧才报「已就位」，Rust 再在上面出够帧才挖洞。预绘制可能不来（NativeActivity
    // 接管了窗口表面，视图树不画），100 ms 兜底。
    private fun notifyPlaced(view: View, seq: Long) {
        var done = false
        val report = {
            if (!done) {
                done = true
                Choreographer.getInstance().postFrameCallback { nativeVideoLayerPlaced(seq) }
            }
        }
        val observer = view.viewTreeObserver
        observer.addOnPreDrawListener(object : ViewTreeObserver.OnPreDrawListener {
            override fun onPreDraw(): Boolean {
                if (observer.isAlive) observer.removeOnPreDrawListener(this)
                report()
                return true
            }
        })
        view.postDelayed({ report() }, 100)
    }

    // ------------------------------------------------------------ 外部链接

    /// 启动时带进来的链接，只给一次。
    fun takeLaunchUrl(): String? {
        val intent = intent ?: return null
        if (intent.action != Intent.ACTION_VIEW) return null
        val url = intent.dataString
        intent.data = null
        return url
    }

    // singleTask：应用已经在跑时，别处点进来的链接从这里到。
    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        takeLaunchUrl()?.let { nativeOpenUrl(it) }
    }
}
