// UIKit 事件循环由 Slint 的 winit 后端创建，避免再起第二个 UIApplication。
extern void wry_probe_main(void);
int main(void) { wry_probe_main(); return 0; }
