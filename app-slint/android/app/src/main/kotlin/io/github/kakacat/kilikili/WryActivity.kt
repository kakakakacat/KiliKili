package io.github.kakacat.kilikili

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.result.ActivityResult

// 极验网页（#410 / #448）：NativeActivity 独占 Window 的绘制，WebView 放到这个
// 独立 Activity；关闭（含返回键）后回到 Slint。Wry 生成的 Kotlin 文件按名字
// 找这个类，它要的几个方法照 Wry 自带的 WryActivity 写。
class WryActivity : Activity() {
    val id: Int get() = hashCode()
    private var webView: RustWebView? = null
    private var permissionListener: ((Boolean?) -> Unit)? = null
    private var activityListener: ((ActivityResult?) -> Unit)? = null
    private external fun setup()
    private external fun dispose()

    companion object { private var pipeReady = false; init { System.loadLibrary("kilikili_slint") } }

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        setup()
        if (!pipeReady) { Rust.onFirstActivityCreateWry(); pipeReady = true }
    }

    fun getAppClass(name: String): Class<*> = Class.forName(name)
    fun onWebViewHistoryChanged(view: WebView) {}
    fun setWebView(view: RustWebView) {
        hideWebView()
        webView = view
    }

    fun hideWebView() {
        webView?.let { view ->
            (view.parent as? ViewGroup)?.removeView(view)
            view.stopLoading()
            view.destroy()
        }
        webView = null
    }

    fun requestPermissions(permissions: Array<String>, listener: (Boolean?) -> Unit) {
        permissionListener = listener
        requestPermissions(permissions, 410)
    }

    override fun onRequestPermissionsResult(code: Int, permissions: Array<String>, results: IntArray) {
        super.onRequestPermissionsResult(code, permissions, results)
        if (code == 410) { permissionListener?.invoke(results.isNotEmpty() && results.all { it == 0 }); permissionListener = null }
    }

    fun launchActivityForResult(intent: Intent, listener: (ActivityResult?) -> Unit) {
        activityListener = listener
        startActivityForResult(intent, 410)
    }

    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        super.onActivityResult(request, result, data)
        if (request == 410) { activityListener?.invoke(ActivityResult(result, data)); activityListener = null }
    }

    override fun onPause() { webView?.onPause(); super.onPause() }
    override fun onResume() { super.onResume(); webView?.onResume() }
    override fun onDestroy() {
        webView?.let { Rust.onWebviewDestroy(this, it.id) }
        dispose()
        hideWebView()
        super.onDestroy()
    }
    @Suppress("DEPRECATION")
    override fun onBackPressed() {
        finish()
    }
}
