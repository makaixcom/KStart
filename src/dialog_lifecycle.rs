//! 弹窗结束时排除主窗口的自动激活，子编辑器仍由系统返回原父窗口。
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, LPARAM},
    UI::{
        Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
        WindowsAndMessaging::{
            DestroyWindow, DialogBoxIndirectParamW, IsWindow, DLGPROC, DLGTEMPLATE,
        },
    },
};

fn main_window() -> HWND {
    crate::APP_STATE.with(|cell| {
        cell.try_borrow()
            .ok()
            .and_then(|guard| guard.as_ref().map(|app| app.main_hwnd))
            .unwrap_or(0)
    })
}

/// 记录原启用状态，保证嵌套弹窗不会提前启用主窗口。
struct MainActivationGuard {
    hwnd: HWND,
    enabled: bool,
}
impl MainActivationGuard {
    unsafe fn new() -> Self {
        let hwnd = main_window();
        crate::advanced_window::sync_hover_position(hwnd);
        let enabled = hwnd != 0 && IsWindowEnabled(hwnd) != 0;
        if enabled {
            EnableWindow(hwnd, 0);
        }
        Self { hwnd, enabled }
    }
}
impl Drop for MainActivationGuard {
    fn drop(&mut self) {
        unsafe {
            crate::advanced_window::sync_hover_position(self.hwnd);
            if self.enabled && IsWindow(self.hwnd) != 0 {
                EnableWindow(self.hwnd, 1);
            }
        }
    }
}

/// 主窗口入口手动维持模态禁用，不让 DialogBox 的结束逻辑激活主窗口。
/// 真正的父编辑器仍作为 owner，保留 Windows 的焦点和草稿恢复行为。
pub unsafe fn show_modal(
    instance: HINSTANCE,
    template: *const DLGTEMPLATE,
    owner: HWND,
    proc: DLGPROC,
    param: LPARAM,
) -> isize {
    with_modal_owner(owner, |owner| {
        DialogBoxIndirectParamW(instance, template, owner, proc, param)
    })
}

/// 文件和目录等系统对话框也共用相同的 owner 与悬停恢复边界。
pub unsafe fn with_modal_owner<T>(owner: HWND, show: impl FnOnce(HWND) -> T) -> T {
    let main = main_window();
    let _guard = (owner == main && main != 0).then(|| MainActivationGuard::new());
    crate::advanced_window::sync_hover_position(main);
    let result = show(if owner == main { 0 } else { owner });
    crate::advanced_window::sync_hover_position(main);
    result
}

/// 无模式弹窗同样要防止 DestroyWindow 把前台焦点交给主窗口。
pub unsafe fn destroy(hwnd: HWND) {
    let _guard = MainActivationGuard::new();
    DestroyWindow(hwnd);
}
