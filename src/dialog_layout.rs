//! 弹窗统一缩放、子控件布局和皮肤管理器左右分隔条。
use std::{cell::RefCell, mem, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Input::KeyboardAndMouse::{ReleaseCapture, SetCapture},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const SUBCLASS: usize = 0x4b5301;
const GRIP: i32 = 0x4b53;
#[derive(Clone)]
struct Child {
    hwnd: HWND,
    rect: RECT,
}
#[derive(Clone)]
struct Layout {
    base: (i32, i32),
    children: Vec<Child>,
    grip: HWND,
    custom: bool,
    skin: bool,
    split: i32,
    dragging: bool,
}

unsafe fn client(hwnd: HWND) -> RECT {
    let mut r = mem::zeroed();
    GetClientRect(hwnd, &mut r);
    r
}
unsafe fn move_control(hwnd: HWND, mut x: i32, mut y: i32, mut w: i32, mut h: i32) {
    let mut class = [0u16; 32];
    let len = GetClassNameW(hwnd, class.as_mut_ptr(), 32);
    if GetDlgCtrlID(hwnd) != GRIP
        && String::from_utf16_lossy(&class[..len.max(0) as usize]).eq_ignore_ascii_case("SCROLLBAR")
    {
        let thin = crate::dialog_scrollbars::WIDTH;
        if GetWindowLongW(hwnd, GWL_STYLE) as u32 & SBS_VERT as u32 != 0 {
            x += (w - thin) / 2;
            w = thin;
        } else {
            y += (h - thin) / 2;
            h = thin;
        }
    }
    SetWindowPos(
        hwnd,
        0,
        x,
        y,
        w.max(1),
        h.max(1),
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}
unsafe extern "system" fn collect(hwnd: HWND, param: LPARAM) -> i32 {
    let (parent, children) = &mut *(param as *mut (HWND, Vec<Child>));
    if GetParent(hwnd) == *parent
        && GetPropW(hwnd, crate::to_wide(crate::dialog_scrollbars::SOURCE).as_ptr()) == 0 {
        let mut rect = mem::zeroed();
        GetWindowRect(hwnd, &mut rect);
        MapWindowPoints(0, *parent, &mut rect as *mut RECT as *mut POINT, 2);
        children.push(Child { hwnd, rect });
    }
    1
}

/// 创建控件后、释放 APP_STATE 借用后安装，窗口自身持有布局状态。
pub unsafe fn install(hwnd: HWND, custom: bool) {
    install_live_resize(hwnd);
    let base = client(hwnd);
    let mut children = (hwnd, Vec::new());
    EnumChildWindows(hwnd, Some(collect), &mut children as *mut _ as LPARAM);
    let skin = GetDlgItem(hwnd, crate::native_dialogs::ID_SKIN_LIST) != 0;
    // 皮肤列表滚动应局部更新，整窗合成会使未变化的预览区反复重绘。
    let grip = CreateWindowExW(
        0,
        crate::to_wide("SCROLLBAR").as_ptr(),
        ptr::null(),
        WS_CHILD | WS_VISIBLE | SBS_SIZEGRIP as u32 | SBS_SIZEBOXBOTTOMRIGHTALIGN as u32,
        base.right - 15,
        base.bottom - 15,
        15,
        15,
        hwnd,
        GRIP as _,
        0,
        ptr::null(),
    );
    let state = Box::new(RefCell::new(Layout {
        base: (base.right, base.bottom),
        children: children.1,
        grip,
        custom,
        skin,
        split: 210,
        dragging: false,
    }));
    let data = Box::into_raw(state);
    SetPropW(
        hwnd,
        crate::to_wide("KStart.DialogLayout").as_ptr(),
        data as isize,
    );
    SetWindowSubclass(hwnd, Some(proc), SUBCLASS, data as usize);
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32 | WS_THICKFRAME | WS_CLIPCHILDREN;
    SetWindowLongW(hwnd, GWL_STYLE, style as i32);
    let mut bounds = RECT {
        right: base.right,
        bottom: base.bottom,
        ..mem::zeroed()
    };
    if !custom {
        AdjustWindowRectEx(
            &mut bounds,
            style,
            0,
            GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
        );
    }
    SetWindowPos(
        hwnd,
        0,
        0,
        0,
        if skin { 600 } else { bounds.right - bounds.left },
        if skin { 500 } else { bounds.bottom - bounds.top },
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
    );
    center_on_screen(hwnd);
}

pub unsafe fn skin_split(hwnd: HWND) -> i32 {
    let data = GetPropW(hwnd, crate::to_wide("KStart.DialogLayout").as_ptr());
    if data != 0 {
        if let Ok(state) = (*(data as *const RefCell<Layout>)).try_borrow() {
            return state.split;
        }
    }
    194
}

pub unsafe fn base_size(hwnd: HWND) -> (i32, i32) {
    let data = GetPropW(hwnd, crate::to_wide("KStart.DialogLayout").as_ptr());
    if data != 0 {
        if let Ok(state) = (*(data as *const RefCell<Layout>)).try_borrow() {
            return state.base;
        }
    }
    let size = client(hwnd);
    (size.right.max(1), size.bottom.max(1))
}

/// 自绘背景和控件使用同一基准坐标，缩放后绘制与点击保持一致。
pub unsafe fn begin_paint_scale(hwnd: HWND, dc: HDC, base: (i32, i32)) -> i32 {
    let saved = SaveDC(dc);
    let size = client(hwnd);
    SetMapMode(dc, MM_ANISOTROPIC);
    SetWindowExtEx(dc, base.0, base.1, ptr::null_mut());
    SetViewportExtEx(dc, size.right.max(1), size.bottom.max(1), ptr::null_mut());
    saved
}

pub unsafe fn logical_mouse(hwnd: HWND, lp: LPARAM, base: (i32, i32)) -> LPARAM {
    let size = client(hwnd);
    let x = (lp as i16 as i32) * base.0 / size.right.max(1);
    let y = ((lp >> 16) as i16 as i32) * base.1 / size.bottom.max(1);
    (x as u16 as usize | ((y as u16 as usize) << 16)) as LPARAM
}

fn split_limit(split: i32, width: i32) -> i32 {
    split.clamp(120, (width - 224).max(120))
}
unsafe fn arrange(hwnd: HWND, state: &Layout) {
    let size = client(hwnd);
    let (w, h) = (size.right.max(1), size.bottom.max(1));
    let system = crate::hotkey_dialog::layout_system_dialog(hwnd);
    let search = GetDlgItem(hwnd, crate::search_dialog::ID_QUERY) != 0
        && GetDlgItem(hwnd, crate::search_dialog::ID_RESULTS) != 0;
    for child in &state.children {
        let r = child.rect;
        if state.skin || system {
            continue;
        }
        if search {
            // 搜索窗只拉伸结果列表，其余控件保持原尺寸；底栏跟随窗口下沿。
            let id = GetDlgCtrlID(child.hwnd);
            let (dx, dy) = (w - state.base.0, h - state.base.1);
            let result = id == crate::search_dialog::ID_RESULTS;
            let bottom = r.top >= state.base.1 - 40;
            move_control(child.hwnd,
                r.left + if id == IDCANCEL { dx } else { 0 },
                r.top + if bottom { dy } else { 0 },
                r.right - r.left + if result { dx } else { 0 },
                r.bottom - r.top + if result { dy } else { 0 });
            continue;
        }
        move_control(
            child.hwnd,
            r.left * w / state.base.0,
            r.top * h / state.base.1,
            (r.right - r.left) * w / state.base.0,
            (r.bottom - r.top) * h / state.base.1,
        );
    }
    if state.skin {
        let split = split_limit(state.split, w);
        crate::skin_manager::arrange(hwnd, w, h, split);
    }
    move_control(state.grip, w - 15, h - 15, 15, 15);
    InvalidateRect(hwnd, ptr::null(), 0);
}

unsafe extern "system" fn proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> isize {
    let cell = &*(data as *const RefCell<Layout>);
    if msg == WM_NCDESTROY {
        RemovePropW(hwnd, crate::to_wide("KStart.DialogLayout").as_ptr());
        RemoveWindowSubclass(hwnd, Some(proc), SUBCLASS);
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        drop(Box::from_raw(data as *mut RefCell<Layout>));
        return result;
    }
    // 状态仅用于计算布局；会同步发送消息的窗口操作放到借用之外。
    if msg == WM_SIZE && wp != SIZE_MINIMIZED as usize {
        let layout = cell.try_borrow().ok().map(|s| s.clone());
        if let Some(layout) = layout {
            arrange(hwnd, &layout);
        }
    }
    if msg == WM_GETMINMAXINFO {
        if let Ok(s) = cell.try_borrow() {
            let search = GetDlgItem(hwnd, crate::search_dialog::ID_RESULTS) != 0;
            let mut r = RECT {
                right: if search { s.base.0 } else { s.base.0 * 4 / 5 },
                bottom: if search { s.base.1 } else { s.base.1 * 4 / 5 },
                ..mem::zeroed()
            };
            if !s.custom {
                AdjustWindowRectEx(
                    &mut r,
                    GetWindowLongW(hwnd, GWL_STYLE) as u32,
                    0,
                    GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
                );
            }
            let limits = &mut *(lp as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT {
                x: r.right - r.left,
                y: r.bottom - r.top,
            };
            return 0;
        }
    }
    let Ok(mut state) = cell.try_borrow_mut() else {
        return DefSubclassProc(hwnd, msg, wp, lp);
    };
    if state.custom && msg == WM_NCCALCSIZE {
        return 0;
    }
    if msg == WM_NCHITTEST && state.custom {
        let mut point = POINT {
            x: lp as i16 as i32,
            y: (lp >> 16) as i16 as i32,
        };
        ScreenToClient(hwnd, &mut point);
        let r = client(hwnd);
        if point.x >= r.right - 16 && point.y >= r.bottom - 16 {
            return HTBOTTOMRIGHT as isize;
        }
    }
    if state.skin {
        let x = lp as i16 as i32;
        let y = (lp >> 16) as i16 as i32;
        let r = client(hwnd);
        let near =
            (x - split_limit(state.split, r.right)).abs() <= 5 && y >= 12 && y < r.bottom - 52;
        if msg == WM_LBUTTONDOWN && near {
            state.dragging = true;
            drop(state);
            SetCapture(hwnd);
            return 0;
        }
        if msg == WM_MOUSEMOVE && state.dragging {
            state.split = split_limit(x, r.right);
            drop(state);
            SendMessageW(hwnd, WM_SIZE, 0, 0);
            return 0;
        }
        if msg == WM_LBUTTONUP && state.dragging {
            state.dragging = false;
            drop(state);
            ReleaseCapture();
            return 0;
        }
        if msg == WM_CAPTURECHANGED {
            state.dragging = false;
        }
        if msg == WM_SETCURSOR && (lp as u16 as u32 == HTCLIENT) {
            let mut point = mem::zeroed();
            GetCursorPos(&mut point);
            ScreenToClient(hwnd, &mut point);
            if (point.x - split_limit(state.split, r.right)).abs() <= 5
                && point.y >= 12
                && point.y < r.bottom - 52
            {
                SetCursor(LoadCursorW(0, IDC_SIZEWE));
                return 1;
            }
        }
    }
    drop(state);
    DefSubclassProc(hwnd, msg, wp, lp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skin_split_keeps_both_panes_visible() {
        assert_eq!(split_limit(-100, 430), 120);
        assert_eq!(split_limit(999, 430), 206);
        assert_eq!(split_limit(400, 800), 400);
    }
}

/// 应用弹窗统一在所属显示器工作区居中，不依赖主窗口的位置。
pub unsafe fn center_on_screen(hwnd: HWND) {
    let owner = GetParent(hwnd);
    let monitor = MonitorFromWindow(if owner != 0 { owner } else { hwnd }, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = mem::zeroed();
    info.cbSize = mem::size_of_val(&info) as u32;
    let mut rect: RECT = mem::zeroed();
    if GetMonitorInfoW(monitor, &mut info) == 0 || GetWindowRect(hwnd, &mut rect) == 0 { return; }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let work = info.rcWork;
    SetWindowPos(hwnd, 0, work.left + ((work.right-work.left-w)/2).max(0),
        work.top + ((work.bottom-work.top-h)/2).max(0), 0, 0,
        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
}

/// 在窗口自身处理交互缩放，不修改系统“拖动时显示窗口内容”设置。
pub unsafe fn install_live_resize(hwnd: HWND) {
    // 页内控件与标签页是同级窗口。合成绘制时标签页必须在底层并裁掉同级控件区域，
    // 否则不透明的标签页背景会盖住整个表单。
    unsafe extern "system" fn prepare_tab(child: HWND, _: LPARAM) -> i32 {
        let mut class = [0u16; 32];
        let len = GetClassNameW(child, class.as_mut_ptr(), 32);
        if String::from_utf16_lossy(&class[..len.max(0) as usize]) == "SysTabControl32" {
            SetWindowLongW(child, GWL_STYLE,
                (GetWindowLongW(child, GWL_STYLE) as u32 | WS_CLIPSIBLINGS) as i32);
            SetWindowPos(child, HWND_BOTTOM, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        1
    }
    EnumChildWindows(hwnd, Some(prepare_tab), 0);
    // 与添加栏目一致：有标题栏的弹窗统一使用标准系统关闭按钮。
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    if style & WS_CAPTION == WS_CAPTION {
        let size = client(hwnd);
        // 原生控件弹窗不统一强加 WS_EX_COMPOSITED；部分主题控件会因此持续重绘。
        // 需要合成图片的窗口（关于）在创建控件前单独启用。
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & !WS_EX_TOOLWINDOW;
        SetWindowLongW(hwnd, GWL_EXSTYLE, ex_style as i32);
        let style = style | WS_CLIPCHILDREN;
        SetWindowLongW(hwnd, GWL_STYLE, style as i32);
        let mut bounds = RECT { right: size.right, bottom: size.bottom, ..mem::zeroed() };
        AdjustWindowRectEx(&mut bounds, style, 0, ex_style);
        SetWindowPos(hwnd, 0, 0, 0, bounds.right - bounds.left, bounds.bottom - bounds.top,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    SetWindowSubclass(hwnd,Some(live_resize_proc),0x4b534c,0);
    center_on_screen(hwnd);
}
unsafe extern "system" fn live_resize_proc(
    hwnd: HWND, msg:u32, wp:WPARAM, lp:LPARAM, id:usize, _:usize,
)->isize {
    if msg==WM_NCDESTROY { RemoveWindowSubclass(hwnd,Some(live_resize_proc),id); }
    if msg==WM_SIZING && lp!=0 {
        let bounds=*(lp as *const RECT);
        SetWindowPos(hwnd,0,bounds.left,bounds.top,
            (bounds.right-bounds.left).max(1),(bounds.bottom-bounds.top).max(1),
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS);
        RedrawWindow(hwnd,ptr::null(),0,RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
        return 1;
    }
    let result=DefSubclassProc(hwnd,msg,wp,lp);
    if msg==WM_SIZE && wp!=SIZE_MINIMIZED as usize {
        RedrawWindow(hwnd,ptr::null(),0,RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
    }
    result
}
