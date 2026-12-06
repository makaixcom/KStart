//! 辅助窗口使用窄原生 SCROLLBAR，文本和列表仍由原控件处理。
use std::{cell::Cell, mem, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM, RECT, POINT},
    Graphics::Gdi::{MapWindowPoints, ScreenToClient},
    UI::Controls::SetScrollInfo,
    UI::{Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass}, WindowsAndMessaging::*},
};
pub const WIDTH: i32 = 8;
const SUBCLASS: usize = 0x4b5357;
const STATE: &str = "KStart.ThinScrollbars";
pub const SOURCE: &str = "KStart.ScrollbarSource";
struct State { vertical: HWND, horizontal: HWND, syncing: Cell<bool>, width: i32 }
#[derive(Clone, Copy)]
struct Drag { offset: i32, top: i32 }
struct Persistent { drag: Cell<Option<Drag>>, repeat: Cell<Option<usize>> }
const PERSISTENT: &str = "KStart.PersistentScrollbar";

pub unsafe fn install(hwnd: HWND) { install_width(hwnd, WIDTH); }

unsafe fn install_width(hwnd: HWND, width: i32) {
    if hwnd == 0 || GetPropW(hwnd, crate::to_wide(STATE).as_ptr()) != 0 { return; }
    let child = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CHILD != 0;
    let parent = if child { GetParent(hwnd) } else { hwnd };
    let make = |vertical: bool| {
        let bar = CreateWindowExW(if child { 0 } else { WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW }, crate::to_wide("SCROLLBAR").as_ptr(), ptr::null(),
            (if child { WS_CHILD } else { WS_POPUP }) | if vertical { SBS_VERT as u32 } else { SBS_HORZ as u32 },
            0, 0, width, width, parent, 0, 0, ptr::null());
        SetPropW(bar, crate::to_wide(SOURCE).as_ptr(), hwnd);
        bar
    };
    let state = Box::new(State { vertical: make(true), horizontal: make(false), syncing: Cell::new(false), width });
    let data = Box::into_raw(state);
    SetPropW(hwnd, crate::to_wide(STATE).as_ptr(), data as isize);
    SetWindowSubclass(parent, Some(parent_proc), SUBCLASS, 0);
    SetWindowSubclass(hwnd, Some(proc), SUBCLASS, 0);
    SetWindowPos(hwnd, 0, 0, 0, 0, 0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED);
    sync(hwnd);
}

/// 皮肤管理器使用 12 像素扁平滚动条，输入与绘制共用同一套几何。
pub unsafe fn install_persistent(hwnd: HWND) {
    install_width(hwnd, 12);
    let data = GetPropW(hwnd, crate::to_wide(STATE).as_ptr()) as *const State;
    if let Some(state) = data.as_ref() {
        let persistent = Box::into_raw(Box::new(Persistent { drag: Cell::new(None), repeat: Cell::new(None) }));
        SetPropW(state.vertical, crate::to_wide(PERSISTENT).as_ptr(), persistent as isize);
        SetWindowSubclass(state.vertical, Some(persistent_proc), SUBCLASS + 1, persistent as usize);
        SetWindowLongW(hwnd, GWL_STYLE, (GetWindowLongW(hwnd, GWL_STYLE) as u32 | WS_CLIPSIBLINGS) as i32);
        SetWindowPos(state.vertical, HWND_TOP, 0, 0, 0, 0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

/// 箭头、滑块位置和可拖动长度同时用于绘制及命中。
unsafe fn geometry(hwnd: HWND) -> (RECT, SCROLLINFO, i32, i32, i32) {
    let mut area: RECT = mem::zeroed();
    GetClientRect(hwnd, &mut area);
    let mut info: SCROLLINFO = mem::zeroed();
    info.cbSize = mem::size_of::<SCROLLINFO>() as u32;
    info.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
    GetScrollInfo(hwnd, SB_CTL, &mut info);
    let range = (info.nMax as i64 - info.nMin as i64 + 1).max(1);
    let track = (area.bottom - 2 * area.right).max(1);
    let thumb = ((track as i64 * info.nPage as i64 / range) as i32).clamp(18.min(track), track);
    let positions = (range - info.nPage.max(1) as i64).max(1);
    let top = area.right + ((track-thumb) as i64 * (info.nPos-info.nMin) as i64 / positions) as i32;
    (area, info, top, thumb, track-thumb)
}

unsafe fn paint_persistent(hwnd: HWND, dc: windows_sys::Win32::Graphics::Gdi::HDC) {
    use windows_sys::Win32::Graphics::Gdi::*;
    let (area, _, mut top, thumb, _) = geometry(hwnd);
    let state = GetPropW(hwnd, crate::to_wide(PERSISTENT).as_ptr()) as *const Persistent;
    if let Some(drag) = state.as_ref().and_then(|state| state.drag.get()) { top = drag.top; }
    FillRect(dc, &area, GetSysColorBrush(COLOR_BTNFACE));
    let brush = GetSysColorBrush(COLOR_GRAYTEXT);
    FillRect(dc, &RECT {left: 2, right: area.right-2, top, bottom: top+thumb}, brush);
    let center = area.right / 2;
    for row in 0..3 {
        for (top, half) in [(4+row,row), (area.bottom-7+row,2-row)] {
            FillRect(dc, &RECT {left:center-half,right:center+half+1,top,bottom:top+1},brush);
        }
    }
}

unsafe fn scroll_persistent(hwnd: HWND, command: usize) {
    use windows_sys::Win32::Graphics::Gdi::UpdateWindow;
    let source = GetPropW(hwnd, crate::to_wide(SOURCE).as_ptr());
    if source == 0 { return; }
    SendMessageW(source, WM_VSCROLL, command, 0);
    sync(source);
    // 连续拖动时不能等待低优先级 WM_PAINT，列表和滑块在同次滚动中更新。
    UpdateWindow(source);
    UpdateWindow(hwnd);
}

unsafe extern "system" fn persistent_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, data: usize) -> isize {
    use windows_sys::Win32::{Graphics::Gdi::*, UI::Input::KeyboardAndMouse::{SetCapture, ReleaseCapture}};
    if msg == WM_NCDESTROY {
        KillTimer(hwnd, 1);
        RemovePropW(hwnd, crate::to_wide(PERSISTENT).as_ptr());
        RemoveWindowSubclass(hwnd, Some(persistent_proc), id);
        drop(Box::from_raw(data as *mut Persistent));
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    let state = &*(data as *const Persistent);
    if msg == WM_ERASEBKGND { return 1; }
    if msg == WM_PAINT {
        let mut ps: PAINTSTRUCT = mem::zeroed();
        let dc = BeginPaint(hwnd, &mut ps);
        paint_persistent(hwnd, dc);
        EndPaint(hwnd, &ps);
        return 0;
    }
    if matches!(msg, WM_PRINTCLIENT | WM_PRINT) { paint_persistent(hwnd, wp as HDC); return 0; }
    if msg == WM_LBUTTONDOWN {
        let y = (lp >> 16) as i16 as i32;
        let (area, _, top, thumb, _) = geometry(hwnd);
        SetCapture(hwnd);
        if y >= top && y < top+thumb && y >= area.right && y < area.bottom-area.right {
            state.drag.set(Some(Drag { offset: y-top, top }));
        } else {
            let action = if y < area.right { SB_LINEUP } else if y >= area.bottom-area.right { SB_LINEDOWN }
                else if y < top { SB_PAGEUP } else { SB_PAGEDOWN };
            state.repeat.set(Some(action as usize));
            scroll_persistent(hwnd, action as usize);
            SetTimer(hwnd, 1, 350, None);
        }
        return 0;
    }
    if msg == WM_MOUSEMOVE {
        if let Some(mut drag) = state.drag.get() {
            let (area, info, _, _, travel) = geometry(hwnd);
            if travel > 0 {
                let y = (lp >> 16) as i16 as i32;
                let distance = (y-drag.offset-area.right).clamp(0,travel);
                let visual_top = area.right + distance;
                let moved = visual_top != drag.top;
                drag.top = visual_top;
                state.drag.set(Some(drag));
                let range = (info.nMax as i64-info.nMin as i64+1-info.nPage.max(1) as i64).max(0);
                let position = info.nMin + ((distance as i64*range+travel as i64/2)/travel as i64) as i32;
                if position != info.nPos { scroll_persistent(hwnd, SB_THUMBTRACK as usize | ((position as usize & 0xffff)<<16)); }
                if moved { InvalidateRect(hwnd, ptr::null(), 0); UpdateWindow(hwnd); }
            }
        }
        return 0;
    }
    if msg == WM_TIMER && wp == 1 {
        if let Some(action) = state.repeat.get() { scroll_persistent(hwnd, action); SetTimer(hwnd, 1, 50, None); }
        return 0;
    }
    if matches!(msg, WM_LBUTTONUP | WM_CAPTURECHANGED | WM_CANCELMODE) {
        let dragged = state.drag.replace(None).is_some();
        state.repeat.set(None); KillTimer(hwnd,1);
        if dragged { InvalidateRect(hwnd, ptr::null(), 0); UpdateWindow(hwnd); }
        if msg == WM_LBUTTONUP { ReleaseCapture(); }
        return 0;
    }
    if msg == WM_MOUSEWHEEL {
        let source = GetPropW(hwnd, crate::to_wide(SOURCE).as_ptr());
        return SendMessageW(source, msg, wp, lp);
    }
    if msg == WM_KEYDOWN {
        let action = match wp as u32 { 0x26=>SB_LINEUP,0x28=>SB_LINEDOWN,0x21=>SB_PAGEUP,0x22=>SB_PAGEDOWN,0x24=>SB_TOP,0x23=>SB_BOTTOM,_=>return 0 };
        scroll_persistent(hwnd,action as usize); return 0;
    }
    if matches!(msg, WM_SETFOCUS | WM_KILLFOCUS | windows_sys::Win32::UI::Controls::WM_MOUSELEAVE) { return 0; }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe fn sync(hwnd: HWND) {
    let data = GetPropW(hwnd, crate::to_wide(STATE).as_ptr()) as *const State;
    let Some(state) = data.as_ref() else { return; };
    if state.syncing.replace(true) { return; }
    let mut client: RECT = mem::zeroed();
    GetClientRect(hwnd, &mut client);
    let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
    MapWindowPoints(hwnd, if style & WS_CHILD != 0 { GetParent(hwnd) } else { 0 }, &mut client as *mut RECT as *mut POINT, 2);
    for (bar, axis, flag) in [(state.vertical, SB_VERT, WS_VSCROLL), (state.horizontal, SB_HORZ, WS_HSCROLL)] {
        if bar == 0 { continue; }
        let visible = style & flag != 0 && IsWindowVisible(hwnd) != 0;
        if visible {
            let mut info: SCROLLINFO = mem::zeroed();
            info.cbSize = mem::size_of::<SCROLLINFO>() as u32;
            info.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
            GetScrollInfo(hwnd, axis, &mut info);
            info.fMask |= SIF_DISABLENOSCROLL;
            let mut previous: SCROLLINFO = mem::zeroed();
            previous.cbSize = mem::size_of::<SCROLLINFO>() as u32;
            previous.fMask = SIF_RANGE | SIF_PAGE | SIF_POS;
            if GetScrollInfo(bar, SB_CTL, &mut previous) == 0
                || (previous.nMin, previous.nMax, previous.nPage, previous.nPos)
                    != (info.nMin, info.nMax, info.nPage, info.nPos)
            {
                let persistent = GetPropW(bar, crate::to_wide(PERSISTENT).as_ptr()) != 0;
                SetScrollInfo(bar, SB_CTL, &info, (!persistent) as i32);
                if persistent {
                    windows_sys::Win32::Graphics::Gdi::InvalidateRect(bar, ptr::null(), 0);
                    windows_sys::Win32::Graphics::Gdi::UpdateWindow(bar);
                }
            }
            let (x,y,w,h) = if axis == SB_VERT {
                (client.right, client.top, state.width, (client.bottom-client.top).max(1))
            } else {
                (client.left, client.bottom, (client.right-client.left).max(1), state.width)
            };
            // WM_PAINT 也会同步滚动条；状态不变时不能再次移动或要求重绘。
            let mut bounds: RECT = mem::zeroed();
            GetWindowRect(bar, &mut bounds);
            if style & WS_CHILD != 0 {
                MapWindowPoints(0, GetParent(hwnd), &mut bounds as *mut RECT as *mut POINT, 2);
            }
            if (bounds.left, bounds.top, bounds.right - bounds.left, bounds.bottom - bounds.top)
                != (x, y, w, h) || GetWindowLongW(bar, GWL_STYLE) as u32 & WS_VISIBLE == 0
            {
                SetWindowPos(bar, 0, x,y,w,h, SWP_NOACTIVATE | SWP_NOZORDER | SWP_SHOWWINDOW);
            }
        } else if GetWindowLongW(bar, GWL_STYLE) as u32 & WS_VISIBLE != 0 {
            ShowWindow(bar, SW_HIDE);
        }
    }
    state.syncing.set(false);
}

unsafe extern "system" fn parent_proc(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize,
) -> isize {
    if matches!(msg, WM_VSCROLL | WM_HSCROLL) && lp != 0 {
        let bar = lp as HWND;
        let source = GetPropW(bar, crate::to_wide(SOURCE).as_ptr());
        if source != 0 {
            let mut command = wp;
            if matches!((wp & 0xffff) as i32, SB_THUMBTRACK | SB_THUMBPOSITION) {
                let mut info: SCROLLINFO = mem::zeroed();
                info.cbSize = mem::size_of::<SCROLLINFO>() as u32;
                info.fMask = SIF_TRACKPOS;
                GetScrollInfo(bar, SB_CTL, &mut info);
                command = (wp & 0xffff) | ((info.nTrackPos.max(0) as usize & 0xffff) << 16);
            }
            SendMessageW(source, msg, command, 0);
            sync(source);
            return 0;
        }
    }
    if msg == WM_NCDESTROY { RemoveWindowSubclass(hwnd, Some(parent_proc), id); }
    DefSubclassProc(hwnd, msg, wp, lp)
}

unsafe extern "system" fn proc(
    hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize,
) -> isize {
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(proc), id);
        let data = RemovePropW(hwnd, crate::to_wide(STATE).as_ptr()) as *mut State;
        if !data.is_null() {
            let state = Box::from_raw(data);
            for bar in [state.vertical, state.horizontal] {
                if GetPropW(bar, crate::to_wide(SOURCE).as_ptr()) == hwnd { DestroyWindow(bar); }
            }
        }
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if msg == WM_NCHITTEST && matches!(result as u32, HTVSCROLL | HTHSCROLL) {
        let mut point = POINT { x: lp as i16 as i32, y: (lp >> 16) as i16 as i32 };
        let mut client: RECT = mem::zeroed();
        ScreenToClient(hwnd, &mut point);
        GetClientRect(hwnd, &mut client);
        if point.x >= 0 && point.x < client.right && point.y >= 0 && point.y < client.bottom {
            return HTCLIENT as isize;
        }
    }
    if msg == WM_NCCALCSIZE && lp != 0 {
        // 为窄条保留非客户区；控件原有的滚动范围与键盘操作保持有效。
        let data = GetPropW(hwnd, crate::to_wide(STATE).as_ptr()) as *const State;
        let width = data.as_ref().map_or(WIDTH, |state| state.width);
        let rect = &mut *(lp as *mut RECT);
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        if style & WS_VSCROLL != 0 { rect.right += (GetSystemMetrics(SM_CXVSCROLL) - width).max(0); }
        if style & WS_HSCROLL != 0 { rect.bottom += (GetSystemMetrics(SM_CYHSCROLL) - width).max(0); }
    } else if matches!(msg, WM_WINDOWPOSCHANGED | WM_STYLECHANGED | WM_PAINT | WM_SETTEXT
        | WM_VSCROLL | WM_HSCROLL | WM_MOUSEWHEEL | WM_KEYDOWN | WM_SHOWWINDOW)
        || (0x00b0..=0x00df).contains(&msg) || (0x0180..=0x01b0).contains(&msg)
        || (0x1000..=0x10ff).contains(&msg)
    {
        sync(hwnd);
    }
    result
}
