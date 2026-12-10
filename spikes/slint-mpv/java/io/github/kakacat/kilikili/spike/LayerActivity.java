package io.github.kakacat.kilikili.spike;

import android.app.NativeActivity;
import android.graphics.PixelFormat;
import android.os.Bundle;
import android.util.Log;
import android.view.Gravity;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.widget.FrameLayout;

// #784 spike：产品里的 MainActivity（Kotlin）要做的那两件事，这里用最小的 Java 做一遍。
//
// 1. 窗口半透明：NativeActivity 在 onCreate 里把格式设成 RGB_565，挖的洞透不出东西。
// 2. 视频图层放在窗口**之下**。试过、走不通的两条（记录在案，别再试）：
//    - NDK ASurfaceControl_createFromWindow(主窗口)：返回空。主窗口的 Surface 来自
//      BLASTBufferQueue.createSurface()，不带 SurfaceControl 句柄。
//    - getRootSurfaceControl().buildReparentTransaction()（API 33）：挂上去了，但挂在
//      「Bounds for …」容器下，那个容器是窗口缓冲层 z=0 的子层，只能叠在窗口**之上**，
//      setLayer(-1) 只在容器内部排序。它是给覆盖层用的。
//    能走通的是 SurfaceView：框架把它的表面放在窗口缓冲层的相对下方（z<0 的 relative
//    layer），API 1 就有，不受 API 29/33 限制。这里把一个 SurfaceView 加进 NativeActivity
//    的内容视图，Rust 拿它的 Surface 用 EGL 画。
//
// Rust 经 JNI 调 createVideoLayer / setVideoGeometry，轮询 videoSurface / surfaceGen / layerError。
public class LayerActivity extends NativeActivity {
    private static final String TAG = "kk-layer";

    public volatile android.view.Surface videoSurface;
    /** 每次 surfaceCreated / surfaceDestroyed 加一，Rust 据此重建 EGL 表面。 */
    public volatile int surfaceGen;
    public volatile String layerError;
    /** Rust 渲染线程放掉 EGL 表面后写成 surfaceGen（surfaceDestroyed 要等它）。 */
    public volatile int releasedGen;

    private SurfaceView view;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        getWindow().setFormat(PixelFormat.TRANSLUCENT);
    }

    /** 任意线程调。 */
    public void createVideoLayer(final int x, final int y, final int w, final int h) {
        runOnUiThread(() -> {
            try {
                if (view == null) {
                    view = new SurfaceView(this);
                    view.getHolder().setFormat(PixelFormat.OPAQUE);
                    view.getHolder().addCallback(callback);
                    // 加到 DecorView 上：它的原点就是窗口原点，与 Slint 报的物理像素坐标同一系。
                    // addContentView 的原点是内容区（实测下移 160 px），对不上。
                    ((android.view.ViewGroup) getWindow().getDecorView()).addView(view, params(x, y, w, h));
                } else {
                    view.setLayoutParams(params(x, y, w, h));
                }
                view.getHolder().setFixedSize(w, h);
            } catch (Throwable t) {
                layerError = t.toString();
                Log.w(TAG, "createVideoLayer", t);
            }
        });
    }

    /** 任意线程调。 */
    public void setVideoGeometry(int x, int y, int w, int h) {
        createVideoLayer(x, y, w, h);
    }

    private static FrameLayout.LayoutParams params(int x, int y, int w, int h) {
        FrameLayout.LayoutParams p = new FrameLayout.LayoutParams(w, h, Gravity.TOP | Gravity.START);
        p.leftMargin = x;
        p.topMargin = y;
        return p;
    }

    // 只管视频这个 SurfaceView；NativeActivity 自己的窗口表面回调不动。
    private final SurfaceHolder.Callback callback = new SurfaceHolder.Callback() {
        @Override
        public void surfaceCreated(SurfaceHolder holder) {
            videoSurface = holder.getSurface();
            surfaceGen++;
            Log.i(TAG, "视频 SurfaceView 表面已建（第 " + surfaceGen + " 代）");
        }

        @Override
        public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
            Log.i(TAG, "视频表面尺寸 " + width + "x" + height);
        }

        @Override
        public void surfaceDestroyed(SurfaceHolder holder) {
            videoSurface = null;
            int gen = ++surfaceGen;
            // 回调返回后就不许再往这个表面画：等渲染线程放手，最多 500 ms。
            long deadline = System.nanoTime() + 500_000_000L;
            while (releasedGen < gen && System.nanoTime() < deadline) {
                try { Thread.sleep(2); } catch (InterruptedException e) { break; }
            }
            Log.i(TAG, "视频 SurfaceView 表面已销毁（渲染线程" + (releasedGen >= gen ? "已放手" : "500 ms 未放手") + "）");
        }
    };
}
