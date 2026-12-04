package dev.kilikili.wryprobe

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.WebView
import androidx.activity.result.ActivityResult

// NativeActivity 独占 Window 的绘制，WebView 放到独立 Activity；关闭后恢复 Slint。
class WryActivity : Activity() {
    val id: Int get() = hashCode()
    private var webView: RustWebView? = null
    private var permissionListener: ((Boolean?) -> Unit)? = null
    private var activityListener: ((ActivityResult?) -> Unit)? = null
    private external fun setup()
    private external fun dispose()

    companion object { private var pipeReady = false; init { System.loadLibrary("wry_geetest_probe") } }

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
