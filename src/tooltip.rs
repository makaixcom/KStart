//! 简单提示条与标准提示卡共用独立、不抢焦点的窗口。
use crate::{advanced::Key, renderer::{ActivePopupMenu, HitTarget, TextAlign, TextDrawCmd},
    skin_assets::{Canvas, RgbaSurface}, skin_parser::RgbColor, to_wide, APP_STATE};
use std::{cell::RefCell, mem, ptr};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{BeginPaint, ClientToScreen, EndPaint, GetMonitorInfoW,
    MonitorFromRect, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WIDTH: i32 = 230;
struct Frame { canvas: Canvas, texts: Vec<TextDrawCmd> }
thread_local! { static FRAME: RefCell<Option<Frame>> = const { RefCell::new(None) }; }

fn control_label(target: HitTarget) -> Option<&'static str> {
    use crate::skin_parser::ToolButtonKind;
    Some(match target {
        HitTarget::ToolButton(ToolButtonKind::MainMenu) => "打开主菜单",
        HitTarget::ToolButton(ToolButtonKind::Status) => "插件中心",
        HitTarget::ToolButton(ToolButtonKind::Mail) => "邮件检测",
        HitTarget::ToolButton(ToolButtonKind::Category) => "类别管理",
        HitTarget::ToolButton(ToolButtonKind::Backup) => "栏目排序",
        HitTarget::ToolButton(ToolButtonKind::FolderLock) => "添加新栏目",
        HitTarget::ToolButton(ToolButtonKind::ThemeBrush | ToolButtonKind::Hotkey) => "热键管理",
        HitTarget::TitleMin => "最小化",
        HitTarget::TitleSkin => "皮肤",
        HitTarget::TitleClose => "退出",
        HitTarget::SearchBox => "输入后按回车键执行",
        HitTarget::SearchBtn => "搜索选项",
        _ => return None,
    })
}

/// 用稳定数据 ID 跟踪悬停目标，切换分类后不会沿用同一下标的旧提示。
pub(crate) fn hover_content(app: &crate::AppState) -> Option<(String, String)> {
    if let Some(label) = control_label(app.hover_target) {
        return Some((format!("control:{:?}", app.hover_target), label.into()));
    }
    match app.hover_target {
        HitTarget::PreviewIcon => {
            let item = app.user_cfg.recent_item.as_ref()?;
            Some((format!("recent:{}", item.id), item.name.replace(['\r', '\n'], " ")))
        }
        HitTarget::CategoryTab(index) => {
            let category = app.categories.get(index)?;
            Some((format!("category:{}", category.id), category.name.replace(['\r', '\n'], " ")))
        }
        HitTarget::GroupBar(index) | HitTarget::GroupSearch(index) => {
            let group = app.categories.get(app.active_category)?.groups.get(index)?;
            Some((format!("column:{}", group.id), format!("本栏目共用快捷方式 {} 个", group.items.len())))
        }
        HitTarget::ShortcutItem(index) if app.user_cfg.advanced.number(Key::Tooltips) < 2 => {
            let category = app.categories.get(app.active_category)?;
            let group = category.groups.get(category.active_group_index.min(category.groups.len().saturating_sub(1)))?;
            let item = group.items.get(index)?;
            let path = if matches!(item.target_kind, crate::targets::TargetKind::File | crate::targets::TargetKind::Folder) {
                crate::targets::resolve_path(&app.base_dir, &item.target_path).to_string_lossy().into_owned()
            } else { item.target_path.clone() };
            Some((format!("shortcut:{}", item.id), format!("{}\n{}\n{}", item.name.replace(['\r', '\n'], " "), path, item.remark)))
        }
        _ => None,
    }
}

fn text(text: String, x: i32, y: i32, width: i32, bold: bool, color: RgbColor) -> TextDrawCmd {
    TextDrawCmd { text, x, y, w: width, h: 18, color, bold, align: TextAlign::Left,
        mnemonic: false, multiline: false, font_slot: None, text_background: None }
}

/// 导航提示按实际 GDI 字宽折行，避免系统字体回退后名称和数量被省略。
fn navigation_frame(label: &str) -> Frame {
    use windows_sys::Win32::Graphics::Gdi::*;
    const PAD_X: i32 = 4;
    const PAD_Y: i32 = 3;
    unsafe {
        let dc = CreateCompatibleDC(0);
        let font = CreateFontW(-12, 0, 0, 0, FW_NORMAL as i32, 0, 0, 0,
            GB2312_CHARSET as u32, OUT_DEFAULT_PRECIS as u32, 0, DEFAULT_QUALITY as u32, 0, to_wide("宋体").as_ptr());
        if dc == 0 || font == 0 {
            if font != 0 { DeleteObject(font); }
            if dc != 0 { DeleteDC(dc); }
            let mut fallback = frame(label, false, None, None, WIDTH);
            for text in &mut fallback.texts { text.bold = false; }
            return fallback;
        }
        let previous = SelectObject(dc, font);
        let measure = |value: &str| {
            let wide = to_wide(value);
            let mut bounds: RECT = mem::zeroed();
            DrawTextW(dc, wide.as_ptr(), (wide.len() - 1) as i32, &mut bounds,
                DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            (bounds.right - bounds.left, bounds.bottom - bounds.top)
        };
        let mut lines = Vec::new();
        let mut line = String::new();
        for ch in label.chars() {
            let mut candidate = line.clone(); candidate.push(ch);
            if !line.is_empty() && measure(&candidate).0 > WIDTH - PAD_X * 2 {
                lines.push(std::mem::take(&mut line)); line.push(ch);
            } else { line = candidate; }
        }
        lines.push(line);
        let width = (lines.iter().map(|line| measure(line).0).max().unwrap_or(0) + PAD_X * 2)
            .clamp(PAD_X * 2 + 1, WIDTH);
        let line_height = measure("国Ag").1.max(1);
        SelectObject(dc, previous); DeleteObject(font); DeleteDC(dc);
        let height = PAD_Y * 2 + lines.len() as i32 * line_height;
        let mut canvas = Canvas::new(width, height);
        let ink = RgbColor::new(0, 0, 0);
        canvas.fill_rect(0, 0, width, height, RgbColor::new(255, 255, 225));
        canvas.stroke_rect(0, 0, width, height, ink);
        let texts = lines.into_iter().enumerate().map(|(row, line)| {
            let mut command = text(line, PAD_X, PAD_Y + row as i32 * line_height,
                width - PAD_X * 2, false, ink);
            command.h = line_height;
            command
        }).collect();
        Frame { canvas, texts }
    }
}

fn frame(
    label: &str,
    standard: bool,
    icon: Option<&RgbaSurface>,
    bytes: Option<u64>,
    max_width: i32,
) -> Frame {
    let mut fields = label.splitn(3, '\n');
    let title = fields.next().unwrap_or("");
    let path = fields.next().unwrap_or("");
    let remark = fields.next().unwrap_or("");
    let ink = RgbColor::new(0, 0, 0);
    let muted = RgbColor::new(100, 100, 100);
    let mut texts = Vec::new();
    if standard {
        let mut canvas = Canvas::new(WIDTH, 200);
        canvas.fill_rect(0, 0, WIDTH, 200, RgbColor::new(255, 255, 255));
        canvas.stroke_rect(0, 0, WIDTH, 200, RgbColor::new(126, 156, 195));
        canvas.fill_rect(1, 1, WIDTH - 2, 9, RgbColor::new(106, 143, 188));
        if let Some(icon) = icon { canvas.blit(&icon.resize_to(32, 32), 9, 23); }
        texts.push(text(title.into(), 47, 19, WIDTH - 57, true, ink));
        let paths = crate::renderer::wrap_tooltip_line(path, WIDTH - 57);
        for (row, line) in paths.into_iter().take(2).enumerate() {
            texts.push(text(line, 47, 37 + row as i32 * 16, WIDTH - 57, false, muted));
        }
        if let Some(bytes) = bytes {
            texts.push(text(format!("大小：{:.1} MB", bytes as f64 / 1_048_576.0),
                47, 70, WIDTH - 57, false, muted));
        }
        canvas.draw_hline(10, WIDTH - 11, 91, RgbColor::new(126, 156, 195));
        for (row, line) in crate::renderer::wrap_tooltip_line(remark, WIDTH - 24).into_iter().take(5).enumerate() {
            texts.push(text(line, 12, 98 + row as i32 * 18, WIDTH - 24, false, muted));
        }
        Frame { canvas, texts }
    } else {
        let base_width = label.lines().map(crate::renderer::estimate_text_px_width).max().unwrap_or(0)
            .saturating_add(24).clamp(80, WIDTH).min(max_width);
        let path_width = crate::gdi_renderer::measure_default_text_width(path)
            .unwrap_or_else(|| crate::renderer::estimate_text_px_width(path));
        let width = base_width.max(path_width.saturating_add(24)).min(max_width);
        // 提示框因路径扩宽时，标题和备注仍沿用原有的折行宽度。
        let wrap_width = (base_width - 20).max(1);
        let mut y = 7;
        for line in crate::renderer::wrap_tooltip_line(title, wrap_width) {
            texts.push(text(line, 10, y, wrap_width, true, ink)); y += 18;
        }
        texts.push(text(path.into(), 10, y, (width - 20).max(1), false, ink));
        y += 18;
        let separator = y + 3;
        if !remark.is_empty() {
            y += 10;
            for line in crate::renderer::wrap_tooltip_line(remark, wrap_width).into_iter().take(8) {
                texts.push(text(line, 10, y, wrap_width, false, ink)); y += 18;
            }
        }
        let mut canvas = Canvas::new(width, y + 7);
        canvas.fill_rect(0, 0, width, y + 7, RgbColor::new(255, 255, 225));
        canvas.stroke_rect(0, 0, width, y + 7, ink);
        if !remark.is_empty() { canvas.draw_hline(10, width - 11, separator, muted); }
        Frame { canvas, texts }
    }
}

pub unsafe fn sync(owner: HWND) {
    let plan = APP_STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        // 控件、分类和栏目共用简短文字提示；快捷方式保留原有提示条设置。
        let navigation = control_label(app.hover_target).is_some()
            || matches!(app.hover_target, HitTarget::PreviewIcon | HitTarget::CategoryTab(_) | HitTarget::GroupBar(_) | HitTarget::GroupSearch(_));
        let kind = if navigation { 0 } else { app.user_cfg.advanced.number(Key::Tooltips) };
        let desired = app.advanced_window.tooltip.as_ref().filter(|_| kind < 2
            && app.modal_hwnd == 0 && app.popup_menu == ActivePopupMenu::None
            && IsWindowVisible(owner) != 0 && IsIconic(owner) == 0)
            .map(|(x, y, label)| (*x, *y, label.clone(), kind));
        if desired == app.advanced_window.shown_tooltip { return None; }
        let old = app.advanced_window.tooltip_hwnd;
        app.advanced_window.tooltip_hwnd = 0;
        app.advanced_window.shown_tooltip = desired.clone();
        let icon = if let HitTarget::ShortcutItem(index) = app.hover_target {
            app.categories.get(app.active_category).and_then(|cat| cat.groups.get(cat.active_group_index))
                .and_then(|group| group.items.get(index)).and_then(|item| item.custom_icon_16.as_ref()
                    .or_else(|| app.builtin_icons.app_icons.get(&item.icon_key))).cloned()
        } else { None };
        Some((old, desired, icon, navigation))
    });
    let Some((old, desired, icon, navigation)) = plan else { return; };
    if old != 0 { DestroyWindow(old); }
    FRAME.with(|slot| { if let Ok(mut slot) = slot.try_borrow_mut() { *slot = None; } });
    let Some((x, y, label, kind)) = desired else { return; };
    let bytes = label.split('\n').nth(1).and_then(|path| std::fs::metadata(path).ok())
        .filter(|meta| meta.is_file()).map(|meta| meta.len());
    let mut origin = POINT { x, y };
    ClientToScreen(owner, &mut origin);
    let anchor = RECT { left: origin.x, top: origin.y, right: origin.x + 1, bottom: origin.y + 1 };
    let mut monitor: MONITORINFO = mem::zeroed();
    monitor.cbSize = mem::size_of::<MONITORINFO>() as u32;
    let has_work_area = GetMonitorInfoW(MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST), &mut monitor) != 0;
    let max_width = if has_work_area {
        (monitor.rcWork.right - monitor.rcWork.left).max(1)
    } else {
        WIDTH
    };
    let view = if navigation {
        navigation_frame(&label)
    } else {
        frame(&label, kind == 1, icon.as_ref(), bytes, max_width)
    };
    let (width, height) = (view.canvas.width, view.canvas.height);
    if has_work_area {
        origin.x = origin.x.clamp(monitor.rcWork.left, (monitor.rcWork.right - width).max(monitor.rcWork.left));
        origin.y = origin.y.clamp(monitor.rcWork.top, (monitor.rcWork.bottom - height).max(monitor.rcWork.top));
    }
    FRAME.with(|slot| { if let Ok(mut slot) = slot.try_borrow_mut() { *slot = Some(view); } });
    let class = to_wide("KStartShortcutTooltipClass");
    let instance = GetModuleHandleW(ptr::null());
    RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wnd_proc), hInstance: instance,
        lpszClassName: class.as_ptr(), ..mem::zeroed() });
    let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
        class.as_ptr(), ptr::null(), WS_POPUP, origin.x, origin.y, width, height,
        owner, 0, instance, ptr::null());
    if hwnd != 0 {
        APP_STATE.with(|cell| { if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() { app.advanced_window.tooltip_hwnd = hwnd; }
        }});
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_NCHITTEST => HTTRANSPARENT as LRESULT,
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_ERASEBKGND => 1,
        WM_PAINT | WM_PRINTCLIENT => {
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let dc = if message == WM_PRINTCLIENT { wparam as windows_sys::Win32::Graphics::Gdi::HDC }
                else { BeginPaint(hwnd, &mut ps) };
            FRAME.with(|slot| { if let Ok(slot) = slot.try_borrow() {
                if let Some(view) = slot.as_ref() {
                    crate::blit_canvas_with_gdi_texts(&view.canvas, &view.texts, None, dc, false, None);
                }
            }});
            if message == WM_PAINT { EndPaint(hwnd, &ps); }
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{advanced_window, AppState, renderer, dialog_tests};

    const EXAMPLE_PATH: &str = r"C:\Program Files\Sangfor\Ingress3.0.7\Ingress.exe";

    unsafe fn hover(owner: HWND, target: HitTarget) {
        let (x, y) = APP_STATE.with(|cell| {
            let guard = cell.try_borrow().unwrap();
            let app = guard.as_ref().unwrap();
            let (w, h) = (app.user_cfg.window_width, app.user_cfg.window_height);
            let (x, y, width, height) = match target {
                HitTarget::CategoryTab(index) => renderer::get_category_tab_rect(&app.skin_cfg, w, h, index),
                HitTarget::GroupBar(index) => {
                    let category = &app.categories[app.active_category];
                    renderer::get_group_bar_rect(&app.skin_cfg, w, h, category.groups.len(), category.active_group_index, index)
                }
                HitTarget::ShortcutItem(index) => {
                    let category = &app.categories[app.active_category];
                    let (_, x, y, width, height) = renderer::compute_visible_shortcut_rects(
                        &app.skin_cfg, w, h, category, &app.user_cfg.advanced, app.advanced_window.shortcut_scroll)
                        .into_iter().find(|item| item.0 == index).unwrap();
                    (x, y, width, height)
                }
                HitTarget::ToolButton(kind) => {
                    let button = app.skin_cfg.tool_buttons.iter().find(|button| button.kind == kind).unwrap();
                    let image = &app.skin_assets.tool_buttons[&kind].normal;
                    (button.left.resolve(w, h), button.top.resolve(w, h), image.width as i32, image.height as i32)
                }
                HitTarget::TitleMin => app.skin_cfg.title_btn_min.resolve_rect(w, h),
                HitTarget::TitleSkin => app.skin_cfg.title_btn_skin.resolve_rect(w, h),
                HitTarget::TitleClose => app.skin_cfg.title_btn_close.resolve_rect(w, h),
                HitTarget::SearchBox => app.skin_cfg.search_box_layout.resolve_rect(w, h),
                HitTarget::SearchBtn => app.skin_cfg.search_btn_layout.resolve_rect(w, h),
                HitTarget::PreviewIcon => app.skin_cfg.preview_icon_box.resolve_rect(w, h),
                _ => unreachable!(),
            };
            (x + width / 2, y + height / 2)
        });
        let mut local = POINT { x, y };
        let recipient = if target == HitTarget::SearchBox {
            let edit = crate::main_search::control(owner); assert_ne!(edit, 0);
            windows_sys::Win32::Graphics::Gdi::MapWindowPoints(owner, edit, &mut local, 1); edit
        } else { owner };
        SendMessageW(recipient, WM_MOUSEMOVE, 0, (local.x as u16 as usize | ((local.y as u16 as usize) << 16)) as isize);
        APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().hover_target, target));
        let mut bounds: RECT = mem::zeroed(); GetWindowRect(owner, &mut bounds);
        let point = POINT { x: bounds.left + x, y: bounds.top + y };
        advanced_window::tick_at(owner, point);
        std::thread::sleep(std::time::Duration::from_millis(550));
        advanced_window::tick_at(owner, point);
    }

    fn shown(label: &str) -> HWND {
        APP_STATE.with(|cell| {
            let guard = cell.try_borrow().unwrap();
            let app = guard.as_ref().unwrap();
            assert_eq!(app.advanced_window.shown_tooltip.as_ref().map(|tip| tip.2.as_str()), Some(label));
            app.advanced_window.tooltip_hwnd
        })
    }

    #[test]
    fn main_controls_hover_tips_when_requested() {
        let Some(base) = std::env::var_os("KSTART_CONTROL_TOOLTIP_UI_BASE") else { return; };
        use crate::skin_parser::ToolButtonKind;
        use windows_sys::Win32::UI::{Controls::{EM_GETSEL, EM_SETSEL}, Input::KeyboardAndMouse::{GetFocus, SetFocus}};
        let base = std::path::PathBuf::from(base);
        let mut config = crate::config::UserConfig::default();
        config.configured_skin = Some("LiveMessenger(搜索版)".into());
        config.window_width = 446; config.window_height = 680;
        for key in [Key::AutoHide, Key::FocusOnHover, Key::HoverSwitch] { config.advanced.set(key, "0".into()); }
        config.save(&base);
        let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
        let mut recent = app.categories[0].groups[0].items[0].clone();
        recent.name = "当前快捷方式测试".into();
        app.user_cfg.recent_item = Some(recent);
        APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let class = to_wide("KStartControlTooltipRegression");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(crate::main_wnd_proc), hInstance: instance,
                lpszClassName: class.as_ptr(), ..mem::zeroed() });
            let owner = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
                100, 80, 446, 680, 0, 0, instance, ptr::null());
            assert_ne!(owner, 0);
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = owner);
            ShowWindow(owner, SW_SHOWNOACTIVATE);
            crate::main_search::sync(owner);
            let edit = crate::main_search::control(owner); assert_ne!(edit, 0);
            SetForegroundWindow(owner); SetFocus(edit);
            SetWindowTextW(edit, to_wide("alpha beta").as_ptr());
            SendMessageW(edit, EM_SETSEL, 2, 5);
            let mut rect: RECT = mem::zeroed(); GetWindowRect(owner, &mut rect);
            for (index, (target, label)) in [
                (HitTarget::PreviewIcon, "当前快捷方式测试"),
                (HitTarget::ToolButton(ToolButtonKind::Status), "插件中心"),
                (HitTarget::ToolButton(ToolButtonKind::Mail), "邮件检测"),
                (HitTarget::ToolButton(ToolButtonKind::MainMenu), "打开主菜单"),
                (HitTarget::ToolButton(ToolButtonKind::Category), "类别管理"),
                (HitTarget::ToolButton(ToolButtonKind::Backup), "栏目排序"),
                (HitTarget::ToolButton(ToolButtonKind::FolderLock), "添加新栏目"),
                (HitTarget::ToolButton(ToolButtonKind::ThemeBrush), "热键管理"),
                (HitTarget::TitleMin, "最小化"), (HitTarget::TitleSkin, "皮肤"), (HitTarget::TitleClose, "退出"),
                (HitTarget::SearchBox, "输入后按回车键执行"), (HitTarget::SearchBtn, "搜索选项"),
            ].into_iter().enumerate() {
                hover(owner, target);
                let tip = shown(label);
                assert_ne!(IsWindowVisible(tip), 0);
                crate::dialog_tests::assert_ordinary_window(tip, label);
                assert_eq!(GetFocus(), edit, "提示不能改变输入焦点");
                assert_eq!(crate::native_dialogs::get_ctrl_text(owner, crate::main_search::ID), "alpha beta");
                let (mut start, mut end) = (0u32, 0u32);
                SendMessageW(edit, EM_GETSEL, &mut start as *mut _ as usize, &mut end as *mut _ as isize);
                assert_eq!((start, end), (2, 5), "悬停提示不能更改输入选区");
                FRAME.with(|slot| assert!(slot.borrow().as_ref().unwrap().texts.iter().all(|text| !text.bold)));
                crate::dialog_tests::assert_paint_settles(tip, label);
                crate::dialog_tests::capture_full(tip, &base.join(format!("control-tip-{index}.png")));
                advanced_window::tick_at(owner, POINT { x: rect.right + 20, y: rect.bottom + 20 });
                APP_STATE.with(|cell| {
                    let guard = cell.try_borrow().unwrap(); let app = guard.as_ref().unwrap();
                    assert_eq!(app.advanced_window.tooltip_hwnd, 0);
                    assert_eq!(app.popup_menu, ActivePopupMenu::None, "悬停不能执行按钮操作");
                });
            }
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().user_cfg.recent_item.as_mut().unwrap().name = "更新后的快捷方式".into());
            hover(owner, HitTarget::PreviewIcon); shown("更新后的快捷方式");
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().user_cfg.recent_item = None);
            hover(owner, HitTarget::PreviewIcon);
            APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().advanced_window.tooltip_hwnd, 0));
            DestroyWindow(owner);
        }
        APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
    }

    #[test]
    fn category_and_column_hover_tips_when_requested() {
        let Some(base) = std::env::var_os("KSTART_NAV_TOOLTIP_UI_BASE") else { return; };
        let base = std::path::PathBuf::from(base);
        let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
        for key in [Key::AutoHide, Key::FocusOnHover, Key::HoverSwitch] { app.user_cfg.advanced.set(key, "0".into()); }
        app.user_cfg.advanced.set(Key::Tooltips, "2".into());
        app.categories[0].name = "测试分类甲".into();
        app.categories[0].groups.truncate(1);
        app.categories[0].groups[0].items.truncate(4);
        let count = app.categories[0].groups[0].items.len();
        let mut other = app.categories[0].clone();
        other.id = "cat_tooltip_other".into(); other.name = "测试分类乙".into();
        other.groups[0].id = "col_tooltip_other".into(); other.groups[0].items.truncate(2);
        let mut empty = app.categories[0].groups[0].clone();
        empty.id = "col_tooltip_empty".into(); empty.title = "空栏目".into(); empty.items.clear();
        app.categories[0].groups.push(empty);
        app.categories.truncate(1); app.categories.push(other);
        APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let class = to_wide("KStartNavigationTooltipRegression");
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(crate::main_wnd_proc), hInstance: instance,
                lpszClassName: class.as_ptr(), ..mem::zeroed() });
            let owner = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
                100, 50, 390, 845, 0, 0, instance, ptr::null());
            assert_ne!(owner, 0);
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = owner);
            ShowWindow(owner, SW_SHOWNOACTIVATE);
            let current_thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
            let foreground_thread = GetWindowThreadProcessId(GetForegroundWindow(), ptr::null_mut());
            let attached = foreground_thread != 0 && foreground_thread != current_thread
                && windows_sys::Win32::System::Threading::AttachThreadInput(current_thread, foreground_thread, 1) != 0;
            SetForegroundWindow(owner);
            if attached { windows_sys::Win32::System::Threading::AttachThreadInput(current_thread, foreground_thread, 0); }
            let foreground = GetForegroundWindow();
            assert_eq!(foreground, owner, "悬停验收前主窗口须已在前台");
            hover(owner, HitTarget::CategoryTab(1));
            let category_tip = shown("测试分类乙");
            FRAME.with(|slot| {
                let slot = slot.borrow(); let view = slot.as_ref().unwrap();
                assert!(view.texts.iter().all(|text| !text.bold), "分类和栏目提示使用普通字体");
                assert!(view.canvas.width < 80 && view.canvas.height < 32, "短提示按文字收紧，取消最小宽度限制和多余留白");
            });
            assert_ne!(IsWindowVisible(category_tip), 0);
            assert_eq!(GetForegroundWindow(), foreground, "提示窗口不能抢焦点");
            dialog_tests::assert_paint_settles(category_tip, "分类悬停提示");
            dialog_tests::capture_full(category_tip, &base.join("category-tooltip.png"));
            APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().active_category, 0));
            hover(owner, HitTarget::GroupBar(0));
            let column_tip = shown(&format!("本栏目共用快捷方式 {count} 个"));
            assert_eq!(IsWindow(category_tip), 0, "切换目标后销毁旧提示");
            dialog_tests::assert_paint_settles(column_tip, "栏目悬停提示");
            dialog_tests::capture_full(column_tip, &base.join("column-tooltip.png"));
            hover(owner, HitTarget::GroupBar(1));
            shown("本栏目共用快捷方式 0 个");
            APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap();
                let app = guard.as_mut().unwrap();
                let item = app.categories[0].groups[0].items[0].clone();
                app.categories[0].groups[1].items.push(item);
            });
            hover(owner, HitTarget::GroupBar(1));
            let stable_tip = shown("本栏目共用快捷方式 1 个");
            hover(owner, HitTarget::GroupBar(1));
            assert_eq!(shown("本栏目共用快捷方式 1 个"), stable_tip, "同一目标内容不变时复用原提示窗口");
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().active_category = 1);
            hover(owner, HitTarget::GroupBar(0));
            shown("本栏目共用快捷方式 2 个");
            let mut bounds: RECT = mem::zeroed(); GetWindowRect(owner, &mut bounds);
            advanced_window::tick_at(owner, POINT { x: bounds.right + 20, y: bounds.bottom + 20 });
            APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().advanced_window.tooltip_hwnd, 0));
            let long_name = "很长的分类名称用于验证提示完整折行".repeat(4);
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().categories[1].name = long_name.clone());
            let mut monitor: MONITORINFO = mem::zeroed(); monitor.cbSize = mem::size_of_val(&monitor) as u32;
            GetMonitorInfoW(MonitorFromRect(&bounds, MONITOR_DEFAULTTONEAREST), &mut monitor);
            SetWindowPos(owner, 0, monitor.rcWork.right - (bounds.right - bounds.left),
                monitor.rcWork.bottom - (bounds.bottom - bounds.top), 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            hover(owner, HitTarget::CategoryTab(1));
            let long_tip = shown(&long_name);
            let mut tip_rect: RECT = mem::zeroed(); GetWindowRect(long_tip, &mut tip_rect);
            assert!(tip_rect.left >= monitor.rcWork.left && tip_rect.right <= monitor.rcWork.right
                && tip_rect.top >= monitor.rcWork.top && tip_rect.bottom <= monitor.rcWork.bottom);
            FRAME.with(|slot| assert_eq!(slot.borrow().as_ref().unwrap().texts.iter().map(|text| text.text.as_str()).collect::<String>(), long_name));
            dialog_tests::assert_paint_settles(long_tip, "长分类名称提示");
            dialog_tests::capture_full(long_tip, &base.join("long-category-tooltip.png"));
            // 快捷方式保持“不显示”设置，类别提示仍默认可见。
            hover(owner, HitTarget::ShortcutItem(0));
            APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap(); let app = guard.as_mut().unwrap();
                assert!(hover_content(app).is_none());
                assert_eq!(app.advanced_window.tooltip_hwnd, 0);
                let item = &mut app.categories[1].groups[0].items[0];
                item.name = "认证助手".into();
                item.target_kind = crate::targets::TargetKind::File;
                item.target_path = EXAMPLE_PATH.into();
                item.remark = "这是备注\n第二行备注".into();
            });
            for mode in [0, 1] {
                APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().user_cfg.advanced.set(Key::Tooltips, mode.to_string()));
                hover(owner, HitTarget::ShortcutItem(0));
                let label = APP_STATE.with(|cell| hover_content(cell.try_borrow().unwrap().as_ref().unwrap()).unwrap().1);
                let shortcut_tip = shown(&label);
                assert_eq!(GetForegroundWindow(), foreground, "快捷方式提示不能抢焦点");
                APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().advanced_window.shown_tooltip.as_ref().unwrap().3, mode));
                GetWindowRect(shortcut_tip, &mut tip_rect);
                if mode == 0 {
                    assert!(tip_rect.left >= monitor.rcWork.left && tip_rect.right <= monitor.rcWork.right);
                    FRAME.with(|slot| {
                        let slot = slot.borrow();
                        let view = slot.as_ref().unwrap();
                        assert_eq!(view.texts[1].text, EXAMPLE_PATH);
                        assert_eq!(view.texts[2].text, "这是备注");
                    });
                    dialog_tests::assert_paint_settles(shortcut_tip, "简单快捷方式提示");
                    dialog_tests::capture_full(shortcut_tip, &base.join("shortcut-tooltip.png"));
                } else {
                    assert_eq!(tip_rect.bottom - tip_rect.top, 200, "标准快捷方式提示保留原有卡片布局");
                }
            }
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().advanced_window.tooltip = None);
            sync(owner);
            DestroyWindow(owner);
        }
        APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
    }

    #[test]
    fn simple_path_uses_one_line_within_the_work_area() {
        let label = format!("认证助手\n{EXAMPLE_PATH}\n这是备注\n第二行备注");
        let simple = frame(&label, false, None, None, 1000);
        let path_width = crate::gdi_renderer::measure_default_text_width(EXAMPLE_PATH).unwrap();
        assert!(simple.texts[1].w >= path_width);
        assert!(simple.canvas.width > WIDTH);
        assert_eq!(simple.texts.len(), 4);
        assert_eq!(simple.texts[1].text, EXAMPLE_PATH);
        assert!(!simple.texts[1].multiline);
        let narrow = frame(&label, false, None, None, 160);
        assert_eq!(narrow.canvas.width, 160);
        assert!(narrow.texts[1].w < path_width);
        assert_eq!(narrow.texts[1].text, EXAMPLE_PATH);
        assert_eq!(narrow.texts[2].text, "这是备注");
        let standard = frame(&label, true, None, Some(1_048_576), 1000);
        assert_eq!((standard.canvas.width, standard.canvas.height), (WIDTH, 200));
        assert!(simple.texts.iter().any(|text| text.text.contains("备注")));
        assert!(standard.texts.iter().any(|text| text.text.contains("1.0 MB")));
        if let Some(directory) = std::env::var_os("KSTART_TOOLTIP_PREVIEW_DIR") {
            let directory = std::path::PathBuf::from(directory);
            std::fs::create_dir_all(&directory).unwrap();
            let icon = RgbaSurface::load_file(std::path::Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"), "/assets/icons/app_7zfm.png")));
            let standard = frame(&label, true, icon.as_ref(), Some(1_048_576), 1000);
            for (name, preview) in [("simple.png", simple), ("narrow.png", narrow), ("standard.png", standard)] {
                let pixels = crate::blit_canvas_with_gdi_texts(&preview.canvas, &preview.texts,
                    None, 0, true, None).unwrap();
                crate::save_bgra_to_png(preview.canvas.width as u32, preview.canvas.height as u32,
                    pixels, &directory.join(name)).unwrap();
            }
        }
    }
}
