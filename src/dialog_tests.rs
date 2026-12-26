//! 可选的同进程原生窗口回归：设置 KSTART_UI_BASE 和 KSTART_UI_SHOTS 后启用。
use crate::*;
use std::{
    cell::Cell,
    collections::VecDeque,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    UI::{Controls::*, WindowsAndMessaging::*},
};
const TIMER: usize = 0x4b5354;
#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> i32;
}
/// 系统菜单由当前 UI 线程创建，按系统窗口类查找，避免依赖鼠标捕获实现。
pub(crate) unsafe fn menu_window() -> HWND {
    unsafe extern "system" fn find(hwnd: HWND, lp: LPARAM) -> i32 {
        let mut name = [0u16; 32];
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), 32);
        if String::from_utf16_lossy(&name[..len.max(0) as usize]) == "#32768" {
            *(lp as *mut HWND) = hwnd;
            return 0;
        }
        1
    }
    let mut result = 0;
    EnumThreadWindows(windows_sys::Win32::System::Threading::GetCurrentThreadId(),
        Some(find), &mut result as *mut _ as LPARAM);
    result
}

type Step = Box<dyn FnOnce(HWND)>;

#[test]
fn live_messenger_toolbar_actions_when_requested() {
    let Some(base) = std::env::var_os("KSTART_TOOLBAR_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let shots = base.join("toolbar-shots"); fs::create_dir_all(&shots).unwrap();
    let mut config = UserConfig::default();
    config.configured_skin = Some("LiveMessenger(搜索版)".into());
    config.window_width = 446; config.window_height = 680;
    config.save(&base);
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    app.append_column(0, "第二栏目".into()).unwrap();
    app.user_cfg.startup_lock = false;
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES | ICC_LINK_CLASS });
        let instance = GetModuleHandleW(ptr::null());
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc), hInstance: instance,
            lpszClassName: native.as_ptr(), ..std::mem::zeroed() });
        let class = to_wide("KStartToolbarRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc), hInstance: instance,
            lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        popup::register(instance);
        let main = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
            100, 100, 446, 680, 0, 0, instance, ptr::null());
        assert_ne!(main, 0);
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        ShowWindow(main, SW_SHOWNOACTIVATE);
        let mut previous_x = -1;
        for kind in [ToolButtonKind::MainMenu, ToolButtonKind::Category, ToolButtonKind::Backup,
            ToolButtonKind::FolderLock, ToolButtonKind::ThemeBrush] {
            let (x, y) = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap(); let app = guard.as_ref().unwrap();
                let button = app.skin_cfg.tool_buttons.iter().find(|button| button.kind == kind).unwrap();
                let (w, h) = (app.user_cfg.window_width, app.user_cfg.window_height);
                let point = (button.left.resolve(w, h) + 2, button.top.resolve(w, h) + 2);
                assert_eq!(renderer::hit_test_main(point.0, point.1, w, h, &app.skin_cfg, &app.skin_assets,
                    &app.categories, app.active_category, &app.user_cfg.advanced, 0), HitTarget::ToolButton(kind));
                point
            });
            assert!(x > previous_x, "截图中的五个入口必须保持从左到右的原顺序"); previous_x = x;
            if kind == ToolButtonKind::FolderLock {
                enable(true);
                let expected = "添加栏目";
                let shot = shots.join("new-column.png");
                queue(move |hwnd| {
                    let mut title = [0u16; 80]; let length = GetWindowTextW(hwnd, title.as_mut_ptr(), 80);
                    assert_eq!(String::from_utf16_lossy(&title[..length as usize]), expected);
                    assert_paint_settles(hwnd, expected); capture_full(hwnd, &shot);
                    PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
                });
            }
            let position = (x as u16 as usize | ((y as u16 as usize) << 16)) as isize;
            SendMessageW(main, WM_LBUTTONDOWN, 1, position);
            SendMessageW(main, WM_LBUTTONUP, 0, position);
            match kind {
                ToolButtonKind::MainMenu => {
                    APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().popup_menu, ActivePopupMenu::MainMenu));
                    popup::dismiss(main);
                }
                ToolButtonKind::Category | ToolButtonKind::Backup => {
                    let hwnd = APP_STATE.with(|cell| {
                        let guard = cell.try_borrow().unwrap(); let app = guard.as_ref().unwrap();
                        assert!(if kind == ToolButtonKind::Category { matches!(app.modal, ActiveModal::CategoryManager { .. }) }
                            else { matches!(app.modal, ActiveModal::ColumnSort { .. }) });
                        app.modal_hwnd
                    });
                    assert_ne!(hwnd, 0); SendMessageW(GetDlgItem(hwnd, IDCANCEL), BM_CLICK, 0, 0);
                }
                ToolButtonKind::ThemeBrush => {
                    let hwnd = hotkey_dialog::manager_window();
                    assert_ne!(hwnd, 0);
                    assert_ne!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(main), 0);
                    assert_paint_settles(hwnd, "热键管理");
                    capture_full(hwnd, &shots.join("hotkeys.png"));
                    let point = APP_STATE.with(|cell| {
                        let guard = cell.try_borrow().unwrap();
                        let app = guard.as_ref().unwrap();
                        let btn = app.skin_cfg.tool_buttons.iter().find(|btn| btn.kind == ToolButtonKind::MainMenu).unwrap();
                        let x = btn.left.resolve(app.user_cfg.window_width, app.user_cfg.window_height) + 2;
                        let y = btn.top.resolve(app.user_cfg.window_width, app.user_cfg.window_height) + 2;
                        (x as u16 as usize | ((y as u16 as usize) << 16)) as LPARAM
                    });
                    SendMessageW(main, WM_LBUTTONDOWN, 1, point);
                    SendMessageW(main, WM_LBUTTONUP, 0, point);
                    APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().popup_menu, ActivePopupMenu::MainMenu));
                    assert_ne!(IsWindow(hwnd), 0);
                    popup::dismiss(main);
                    SendMessageW(main, WM_LBUTTONDOWN, 1, position);
                    SendMessageW(main, WM_LBUTTONUP, 0, position);
                    assert_eq!(hotkey_dialog::manager_window(), hwnd);
                    SendMessageW(hwnd, WM_CLOSE, 0, 0);
                    assert_eq!(IsWindow(hwnd), 0);
                }
                ToolButtonKind::FolderLock => {
                    assert!(STEPS.with(|steps| steps.borrow().is_empty()), "按钮必须打开预期的原生编辑器，不能误开皮肤管理器");
                    enable(false);
                }
                _ => unreachable!(),
            }
        }
        APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups.len(), 2));
        // 所有皮肤菜单共用置顶机制，不能随主窗口的普通层级退到任务栏下面。
        for (index, menu) in [ActivePopupMenu::MainMenu, ActivePopupMenu::SearchMode,
            ActivePopupMenu::SkinQuickMenu, ActivePopupMenu::Recent { x: 20, y: 20 },
            ActivePopupMenu::Plugins { count: 20 },
            ActivePopupMenu::ContextMenu { x: 20, y: 20 },
            ActivePopupMenu::ColumnMenu { x: 20, y: 20, category: 0, group: 0 },
            ActivePopupMenu::CategoryMenu { x: 20, y: 20, category: 0 },
            ActivePopupMenu::ItemMenu { x: 20, y: 20, target_shortcut: 0 },
            ActivePopupMenu::TrayStart { category: 0, count: 20, x: 100, y: 100 }].into_iter().enumerate() {
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().popup_menu = menu);
            popup::sync(main);
            let hwnd = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture();
            assert!(popup::is_popup_window(hwnd), "菜单未显示：{menu:?}");
            assert_ne!(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST, 0, "{menu:?}");
            assert_ordinary_window(main, "菜单不能将主窗口置顶");
            capture_full(hwnd, &shots.join(format!("popup-{index}.png")));
            popup::dismiss(main);
            assert_eq!(IsWindow(hwnd), 0);
        }
        // 托盘菜单脱离主窗口显示，打开时仍可取得焦点并通过 Esc 关闭。
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().popup_menu = ActivePopupMenu::MainMenu);
        popup::sync_from_tray(main, POINT { x: GetSystemMetrics(SM_CXSCREEN) - 8, y: GetSystemMetrics(SM_CYSCREEN) - 8 });
        let mut tray_menu: HWND = 0;
        unsafe extern "system" fn find_tray_menu(hwnd: HWND, value: LPARAM) -> i32 {
            if popup::is_popup_window(hwnd) {
                *(value as *mut HWND) = hwnd;
                return 0;
            }
            1
        }
        EnumThreadWindows(windows_sys::Win32::System::Threading::GetCurrentThreadId(),
            Some(find_tray_menu), &mut tray_menu as *mut HWND as LPARAM);
        assert_eq!(GetWindow(tray_menu, GW_OWNER), 0);
        assert_ne!(GetWindowLongW(tray_menu, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST, 0, "托盘菜单必须置顶");
        foreground_for_close_test(tray_menu);
        let mut tray_rect: RECT = std::mem::zeroed();
        assert_ne!(GetWindowRect(tray_menu, &mut tray_rect), 0);
        assert!(tray_rect.right <= GetSystemMetrics(SM_CXSCREEN));
        assert!(tray_rect.bottom <= GetSystemMetrics(SM_CYSCREEN));
        assert_eq!(WindowFromPoint(POINT { x: tray_rect.left + 5, y: tray_rect.bottom - 5 }), tray_menu,
            "右下角菜单必须实际位于任务栏前方并可命中");
        capture_full(tray_menu, &shots.join("tray-menu.png"));
        SendMessageW(tray_menu, WM_KEYDOWN, 0x1b, 0);
        assert_eq!(IsWindow(tray_menu), 0);
        // 走真实托盘消息入口，不能只直接创建菜单而漏掉入口中的主窗口恢复操作。
        for state in ["hidden", "minimized", "docked", "expanded"] {
            prepare_close_state(main, state);
            let before = close_main_snapshot(main);
            SendMessageW(main, advanced_window::TRAY_MESSAGE, 0, WM_RBUTTONUP as LPARAM);
            let menu = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture();
            assert!(popup::is_popup_window(menu));
            assert_eq!(close_main_snapshot(main), before, "托盘右键不能改变主窗口状态：{state}");
            assert_ne!(GetForegroundWindow(), main, "托盘右键不能激活主窗口：{state}");
            capture_full(menu, &shots.join(format!("tray-preserve-{state}.png")));
            SendMessageW(menu, WM_KEYDOWN, 0x1b, 0);
            assert_eq!(close_main_snapshot(main), before, "关闭托盘菜单保留状态：{state}");
            assert_ne!(GetForegroundWindow(), main, "关闭托盘菜单不能激活主窗口：{state}");
        }
        assert_paint_settles(main, "工具栏按钮回归后主界面");
        capture_full(main, &shots.join("main-toolbar.png"));
        DestroyWindow(main);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

#[test]
fn first_run_advanced_defaults_and_existing_choices_when_requested() {
    let Some(base) = std::env::var_os("KSTART_DEFAULT_OPTIONS_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    assert!(!base.join("user/config.ini").exists(), "此回归必须使用没有配置的隔离目录");
    let app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    let keys = [Setting::AutoStart, Setting::AutoHide, Setting::CloseMinimizes];
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc), hInstance: instance,
            lpszClassName: native.as_ptr(), ..std::mem::zeroed() });
        let class = to_wide("KStartDefaultOptionsRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc), hInstance: instance,
            lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let main = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
            100, 100, 390, 845, 0, 0, instance, ptr::null());
        assert_ne!(main, 0);
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        for expected in [true, false] {
            let loaded = UserConfig::load(&base);
            for key in keys { assert_eq!(loaded.advanced.enabled(key), expected); }
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().user_cfg = loaded.clone());
            show_centered_modal(ActiveModal::Advanced(loaded.advanced));
            let dialog = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
            for key in keys {
                let index = advanced::FIELDS[0].iter().position(|field| field.key == key).unwrap();
                assert_eq!(SendMessageW(GetDlgItem(dialog, 2100 + index as i32), BM_GETCHECK, 0, 0), expected as isize);
            }
            assert_paint_settles(dialog, "默认高级设置");
            capture_full(dialog, &base.join(format!("default-options-{expected}.png")));
            SendMessageW(GetDlgItem(dialog, IDCANCEL), BM_CLICK, 0, 0);
            if expected {
                ShowWindow(main, SW_SHOWNOACTIVATE);
                SendMessageW(main, WM_CLOSE, 0, 0);
                assert_ne!(IsWindow(main), 0, "默认点击关闭仅最小化，不能销毁主窗口");
                assert_eq!(IsWindowVisible(main), 0, "默认关闭按钮应隐藏到托盘");
                let mut previous = UserConfig::load(&base);
                for key in keys { previous.advanced.set(key, "0".into()); }
                previous.try_save(&base).unwrap();
            }
        }
        DestroyWindow(main);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

#[test]
fn closing_advanced_does_not_activate_main_when_requested() {
    let Some(base) = std::env::var_os("KSTART_ADVANCED_CLOSE_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let shots = base.join("advanced-close-shots");
    fs::create_dir_all(&shots).unwrap();
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    for (key, value) in [(Setting::AutoHide, "1"), (Setting::HideDelay, "0"),
        (Setting::ShowDelay, "0"), (Setting::FocusOnHover, "1")] {
        app.user_cfg.advanced.set(key, value.into());
    }
    app.user_cfg.save(&base);
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc),
            hInstance: instance, lpszClassName: native.as_ptr(), ..std::mem::zeroed() });
        let class = to_wide("KStartAdvancedCloseRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc),
            hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let mut work: RECT = std::mem::zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as *mut _, 0);
        let main = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
            work.left, work.top + 40, 350, 500, 0, 0, instance, ptr::null());
        assert_ne!(main, 0);
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        let background = CreateWindowExW(0, to_wide("STATIC").as_ptr(), to_wide("关闭设置焦点回归").as_ptr(),
            WS_OVERLAPPEDWINDOW, work.left + 500, work.top + 100, 320, 220, 0, 0, instance, ptr::null());
        ShowWindow(background, SW_SHOWNOACTIVATE);
        for state in ["docked", "expanded", "hidden", "minimized", "disabled"] {
            for command in [IDCANCEL, 0] {
                advanced_window::restore_docked(main);
                ShowWindow(main, SW_SHOWNOACTIVATE);
                let settings = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().user_cfg.advanced.clone());
                let old_delay = settings.text(Setting::HideDelay).to_string();
                show_centered_modal(ActiveModal::Advanced(settings));
                let dialog = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
                let current_thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
                let foreground_thread = GetWindowThreadProcessId(GetForegroundWindow(), ptr::null_mut());
                let attached = foreground_thread != 0 && foreground_thread != current_thread
                    && windows_sys::Win32::System::Threading::AttachThreadInput(current_thread, foreground_thread, 1) != 0;
                SetForegroundWindow(dialog);
                if attached { windows_sys::Win32::System::Threading::AttachThreadInput(current_thread, foreground_thread, 0); }
                assert_eq!(GetForegroundWindow(), dialog, "验收前高级设置必须位于前台");
                let (page, index) = advanced::FIELDS.iter().enumerate().find_map(|(page, fields)|
                    fields.iter().position(|field| field.key == Setting::HideDelay).map(|index| (page, index))).unwrap();
                advanced_dialog::select_page(dialog, page);
                native_dialogs::set_ctrl_text(dialog, 2100 + page as i32 * 100 + index as i32, "9999");
                assert_paint_settles(dialog, "高级设置关闭前");
                capture_full(dialog, &shots.join(format!("settings-{state}-{command}.png")));
                match state {
                    "docked" => {
                        advanced_window::tick_at(main, POINT { x: work.left + 20, y: work.top + 80 });
                        advanced_window::tick_at(main, POINT { x: work.left + 20, y: work.top + 80 });
                        for _ in 0..2 { advanced_window::tick_at(main, POINT { x: work.right - 10, y: work.bottom - 10 }); }
                    }
                    "hidden" => { ShowWindow(main, SW_HIDE); }
                    "minimized" => { ShowWindow(main, SW_SHOWMINNOACTIVE); }
                    "disabled" => { windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(main, 0); }
                    _ => {}
                }
                SetForegroundWindow(dialog);
                assert_eq!(GetForegroundWindow(), dialog, "点击取消前高级设置须处于前台");
                let before_config = fs::read(base.join("user/config.ini")).unwrap();
                if state == "docked" {
                    let region = CreateRectRgn(0, 0, 0, 0);
                    let mut bounds: RECT = std::mem::zeroed();
                    GetWindowRgn(main, region); GetRgnBox(region, &mut bounds); DeleteObject(region);
                    assert!(bounds.right - bounds.left > 0 && bounds.right - bounds.left <= 3, "验收前主窗口必须贴边收起");
                }
                if command == 0 { SendMessageW(dialog, WM_CLOSE, 0, 0); }
                else { SendMessageW(GetDlgItem(dialog, IDCANCEL), BM_CLICK, 0, 0); }
                eprintln!("{state}/{command}: 关闭后主窗口是否前台 {}", GetForegroundWindow() == main);
                assert_eq!(IsWindow(dialog), 0);
                assert_ne!(GetForegroundWindow(), main, "{state}/{command}: 关闭高级设置不能激活主窗口");
                assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(main) != 0, state != "disabled");
                if state == "docked" {
                    let region = CreateRectRgn(0, 0, 0, 0);
                    let mut bounds: RECT = std::mem::zeroed();
                    GetWindowRgn(main, region); GetRgnBox(region, &mut bounds); DeleteObject(region);
                    assert!(bounds.right - bounds.left <= 3, "关闭后保持贴边收起");
                } else if state == "hidden" { assert_eq!(IsWindowVisible(main), 0); }
                else if state == "minimized" { assert_ne!(IsIconic(main), 0); }
                APP_STATE.with(|cell| {
                    let guard = cell.try_borrow().unwrap();
                    assert_eq!(guard.as_ref().unwrap().user_cfg.advanced.text(Setting::HideDelay), old_delay);
                });
                assert_eq!(fs::read(base.join("user/config.ini")).unwrap(), before_config, "取消不能保存设置草稿");
                advanced_window::tick(main);
                assert_ne!(GetForegroundWindow(), main, "关闭后的鼠标采样不能误判为刚移入并抢焦点");
                if state == "disabled" { windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(main, 1); }
            }
        }
        show_centered_modal(ActiveModal::About);
        let about = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        let settings = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().user_cfg.advanced.clone());
        show_centered_modal(ActiveModal::Advanced(settings));
        let dialog = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        SendMessageW(GetDlgItem(dialog, IDCANCEL), BM_CLICK, 0, 0);
        assert_ne!(IsWindow(about), 0, "取消高级设置不能关闭已有的关于窗口");
        assert_eq!(APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd), about);
        assert_ne!(GetForegroundWindow(), main);
        close_modal_window();
        // 子编辑器仍须返回并启用原父设置窗口，保留父窗口未提交的选项。
        show_centered_modal(ActiveModal::RecentSettings);
        let parent = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        SendMessageW(GetDlgItem(parent, 1902), BM_SETCHECK, 1, 0);
        SendMessageW(GetDlgItem(parent, 1901), BM_CLICK, 0, 0);
        let editor = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        assert_ne!(editor, parent);
        assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(parent), 0);
        SendMessageW(GetDlgItem(editor, IDCANCEL), BM_CLICK, 0, 0);
        assert_ne!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(parent), 0);
        assert_eq!(GetForegroundWindow(), parent, "子编辑器取消后须恢复原父设置窗口");
        assert_eq!(SendMessageW(GetDlgItem(parent, 1902), BM_GETCHECK, 0, 0), 1);
        capture_full(parent, &shots.join("parent-restored.png"));
        close_modal_window();
        DestroyWindow(background); DestroyWindow(main);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

#[test]
fn category_manager_docking_and_rename_when_requested() {
    let Some(base) = std::env::var_os("KSTART_CATEGORY_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let shots = base.join("category-shots");
    fs::create_dir_all(&shots).unwrap();
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    for (key, value) in [(Setting::AutoHide, "1"), (Setting::HideDelay, "0"),
        (Setting::ShowDelay, "0"), (Setting::FocusOnHover, "0")] {
        app.user_cfg.advanced.set(key, value.into());
    }
    app.persist_data();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let class = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc),
            hInstance: instance, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let mut monitor: MONITORINFO = std::mem::zeroed();
        monitor.cbSize = std::mem::size_of_val(&monitor) as u32;
        GetMonitorInfoW(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY), &mut monitor);
        let work = monitor.rcWork;
        let main_class = to_wide("KStartCategoryDockRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc),
            hInstance: instance, lpszClassName: main_class.as_ptr(), ..std::mem::zeroed() });
        let main = CreateWindowExW(0, main_class.as_ptr(), ptr::null(), WS_POPUP,
            work.left, work.top + 40, 350, 500, 0, 0, instance, ptr::null());
        assert_ne!(main, 0);
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        ShowWindow(main, SW_SHOWNOACTIVATE);
        show_centered_modal(ActiveModal::CategoryManager {
            selected_idx: 0, renaming: false, rename_buf: String::new(),
        });
        let manager = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        assert_ne!(manager, 0);
        for cycle in 0..3 {
            for _ in 0..2 { advanced_window::tick_at(main, POINT { x: work.left + 20, y: work.top + 80 }); }
            for _ in 0..2 {
                advanced_window::tick_at(main, POINT { x: work.right - 10, y: work.bottom - 10 });
            }
            let region = CreateRectRgn(0, 0, 0, 0);
            let mut bounds: RECT = std::mem::zeroed();
            GetWindowRgn(main, region); GetRgnBox(region, &mut bounds);
            let hidden_width = bounds.right - bounds.left;
            advanced_window::tick_at(main, POINT { x: work.left + 1, y: work.top + 80 });
            GetWindowRgn(main, region); GetRgnBox(region, &mut bounds);
            DeleteObject(region);
            assert!(hidden_width > 0 && hidden_width <= 3,
                "类别管理打开期间主窗口仍须贴边收起：周期 {cycle}，区域宽 {hidden_width}");
            assert!(bounds.right - bounds.left > 3, "移入边缘后应展开");
            assert_ne!(IsWindowVisible(manager), 0);
        }
        assert_paint_settles(main, "类别管理共存贴边展开");
        capture_full(main, &shots.join("main-expanded.png"));
        enable(true);
        let original = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().categories[0].name.clone());
        for (index, command) in [IDCANCEL, 0, IDOK].into_iter().enumerate() {
            let initial_name = original.clone();
            let shot = shots.join(format!("category-rename-{index}.png"));
            queue(move |hwnd| {
                assert_eq!(native_dialogs::get_ctrl_text(hwnd, 1820), initial_name);
                assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(manager), 0);
                assert_paint_settles(hwnd, "类别改名");
                native_dialogs::set_ctrl_text(hwnd, 1820, "类别改名回归");
                capture_full(hwnd, &shot);
                if command == 0 { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
                else { PostMessageW(hwnd, WM_COMMAND, command as usize, 0); }
            });
            SendMessageW(GetDlgItem(manager, native_dialogs::ID_CAT_BTN_RENAME), BM_CLICK, 0, 0);
            assert!(STEPS.with(|steps| steps.borrow().is_empty()), "改名必须打开独立编辑框");
            assert_ne!(IsWindow(manager), 0);
            assert_ne!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(manager), 0);
            let expected = if command == IDOK { "类别改名回归" } else { &original };
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                assert_eq!(app.categories[0].name, expected);
                assert!(matches!(app.modal, ActiveModal::CategoryManager { selected_idx: 0, .. }));
            });
            let data: model::AppDataStore = serde_json::from_slice(&fs::read(base.join("user/data.json")).unwrap()).unwrap();
            assert_eq!(data.categories[0].name, expected);
        }
        capture_full(manager, &shots.join("categories.png"));
        let (column_id, original_column) = APP_STATE.with(|cell| {
            let guard = cell.try_borrow().unwrap();
            let column = &guard.as_ref().unwrap().categories[0].groups[0];
            (column.id.clone(), column.title.clone())
        });
        for (index, command) in [IDCANCEL, 0, IDOK].into_iter().enumerate() {
            let initial_name = original_column.clone();
            let shot = shots.join(format!("column-rename-{index}.png"));
            queue(move |hwnd| {
                assert_eq!(native_dialogs::get_ctrl_text(hwnd, 1820), initial_name);
                assert_paint_settles(hwnd, "栏目改名");
                native_dialogs::set_ctrl_text(hwnd, 1820, "栏目改名回归");
                capture_full(hwnd, &shot);
                if command == 0 { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
                else { PostMessageW(hwnd, WM_COMMAND, command as usize, 0); }
            });
            column_dialog::open(main, 0, 0, column_dialog::Action::Rename);
            let expected = if command == IDOK { "栏目改名回归" } else { &original_column };
            APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups[0].title, expected));
            let data: model::AppDataStore = serde_json::from_slice(&fs::read(base.join("user/data.json")).unwrap()).unwrap();
            assert_eq!(data.columns.iter().find(|column| column.id == column_id).unwrap().name, expected);
        }
        // 相邻窗口与类别管理共存、重复入口及关闭时保留原管理窗口。
        show_centered_modal(ActiveModal::About);
        let about = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        show_centered_modal(ActiveModal::CategoryManager { selected_idx: 1, renaming: false, rename_buf: String::new() });
        assert_eq!(APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd), manager);
        assert_ne!(IsWindow(about), 0);
        activate_modal_window(about); close_modal_window();
        assert_ne!(IsWindow(manager), 0);
        activate_modal_window(manager); close_modal_window();
        DestroyWindow(main);
    }
    enable(false);
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

pub(crate) unsafe fn assert_ordinary_window(hwnd: HWND, name: &str) {
    assert_ne!(IsWindow(hwnd), 0, "{name}: 窗口必须已创建");
    assert_eq!(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST, 0,
        "{name}: 窗口不能进入系统置顶层级");
}

/// 必须运行消息循环：仅 PrintWindow 截图无法发现空闲时的重绘死循环。
pub(crate) unsafe fn assert_paint_settles(hwnd: HWND, name: &str) {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    unsafe extern "system" fn count_paint(
        hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, data: usize,
    ) -> LRESULT {
        if msg == WM_PAINT {
            let count = &*(data as *const Cell<usize>);
            count.set(count.get() + 1);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }
    let count = Cell::new(0usize);
    let id = 0x4b535041;
    SetWindowSubclass(hwnd, Some(count_paint), id, &count as *const _ as usize);
    RedrawWindow(hwnd, ptr::null(), 0, RDW_INVALIDATE | RDW_ALLCHILDREN);
    let deadline = Instant::now() + Duration::from_millis(350);
    while Instant::now() < deadline && count.get() < 200 {
        let mut message: MSG = std::mem::zeroed();
        if PeekMessageW(&mut message, 0, 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    RemoveWindowSubclass(hwnd, Some(count_paint), id);
    eprintln!("{name}: 空闲 350ms 内父窗口绘制 {} 次", count.get());
    assert!(count.get() < 20, "{name}: 空闲窗口反复重绘，疑似闪烁循环（{} 次）", count.get());
}

#[test]
fn native_controls_and_editing_when_requested() {
    let Some(base) = std::env::var_os("KSTART_NATIVE_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let shots = base.join("native-shots");
    fs::create_dir_all(&shots).unwrap();
    let app = AppState::new(base, ActivePopupMenu::None).unwrap();
    let edit = app.make_edit_shortcut_modal(0, 0, 0).unwrap();
    let settings = app.user_cfg.advanced.clone();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES | ICC_LINK_CLASS,
        });
        let class = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(native_modal_wnd_proc),
            hInstance: GetModuleHandleW(ptr::null()),
            hCursor: LoadCursorW(0, IDC_ARROW),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        let modal_class = to_wide(MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(modal_wnd_proc),
            hInstance: GetModuleHandleW(ptr::null()),
            hCursor: LoadCursorW(0, IDC_ARROW),
            lpszClassName: modal_class.as_ptr(),
            ..std::mem::zeroed()
        });
        for (name, modal, input) in [
            ("about", ActiveModal::About, 1703),
            ("shortcut", edit, native_dialogs::ID_EDIT_TITLE),
            ("settings", ActiveModal::Advanced(settings), 0),
            ("categories", ActiveModal::CategoryManager {
                selected_idx: 0, renaming: false, rename_buf: String::new(),
            }, 0),
            ("skins", ActiveModal::SkinManager, 0),
            ("columns", ActiveModal::ColumnSort { selected_idx: 0, dragging_idx: None }, 0),
            ("search", ActiveModal::Search(SearchDialogState::new("程序".into())), 0),
        ] {
            if std::env::var_os("KSTART_ABOUT_UI_ONLY").is_some() && name != "about" { continue; }
            show_centered_modal(modal);
            let hwnd = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
            assert_ne!(hwnd, 0);
            assert_paint_settles(hwnd, name);
            if name == "skins" {
                let mouse = |x: i32| (x as u16 as usize | (100usize << 16)) as LPARAM;
                for x in [240, 160, 280, 180, 240, 160] {
                    SendMessageW(hwnd, WM_LBUTTONDOWN, 1, mouse(dialog_layout::skin_split(hwnd)));
                    SendMessageW(hwnd, WM_MOUSEMOVE, 1, mouse(x));
                    SendMessageW(hwnd, WM_LBUTTONUP, 0, mouse(x));
                    assert_paint_settles(hwnd, "皮肤管理器分隔条拖动");
                    assert_eq!(dialog_layout::skin_split(hwnd), x);
                }
                let mut client: RECT = std::mem::zeroed();
                GetClientRect(hwnd, &mut client);
                // 合成窗口不保证客户区 DC 可读，消息循环收敛后检查导出的客户区画面。
                let shot = shots.join("skins-after-drag.png");
                capture(hwnd, &shot);
                let image = image::open(&shot).unwrap().to_rgb8();
                let pixel = image.get_pixel(237, (client.bottom - 60) as u32).0;
                let color = advanced_style::PAGE.to_le_bytes();
                assert_eq!(pixel, [color[0], color[1], color[2]], "旧分隔条位置必须恢复背景色");
            }
            assert_ne!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION, 0);
            let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            assert_eq!(ex_style & WS_EX_TOOLWINDOW, 0, "{name}: 使用添加栏目的标准标题栏");
            assert_eq!(ex_style & WS_EX_COMPOSITED != 0, name == "about" || name == "skins",
                "{name}: 仅插画窗口和带拖动分隔条的皮肤管理器启用整窗合成");
            if input != 0 {
                let edit = GetDlgItem(hwnd, input);
                let mut class = [0u16; 32];
                let length = GetClassNameW(edit, class.as_mut_ptr(), class.len() as i32);
                assert_eq!(String::from_utf16_lossy(&class[..length as usize]), "Edit");
                if name == "about" {
                    assert_ne!(GetWindowLongW(edit, GWL_STYLE) as u32 & ES_READONLY as u32, 0);
                    assert_ne!(GetDlgItem(hwnd, 1701), 0, "应创建原生 SysLink");
                    let mut client: RECT = std::mem::zeroed();
                    let mut bounds: RECT = std::mem::zeroed();
                    GetClientRect(edit, &mut client);
                    GetWindowRect(edit, &mut bounds);
                    MapWindowPoints(edit, 0, &mut client as *mut RECT as *mut POINT, 2);
                    assert_eq!(bounds.right - client.right - (client.left - bounds.left),
                        GetSystemMetrics(SM_CXVSCROLL), "介绍框保留系统滚动条的完整宽度");
                    assert_eq!(GetWindowLongW(GetDlgItem(hwnd, 1702), GWL_STYLE) as u32 & 0xf,
                        BS_GROUPBOX as u32);
                    let original = native_dialogs::get_ctrl_text(hwnd, input);
                    native_dialogs::set_ctrl_text(hwnd, input, &format!("{original}{}", "\r\n滚动验证".repeat(30)));
                    for _ in 0..12 {
                        SendMessageW(edit, WM_MOUSEWHEEL, ((-120i16 as u16 as usize) << 16) as usize, 0);
                    }
                    assert!(SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0) > 0);
                    for command in [SB_LINEDOWN, SB_PAGEDOWN, SB_BOTTOM, SB_LINEUP, SB_PAGEUP, SB_TOP] {
                        SendMessageW(edit, WM_VSCROLL, command as usize, 0);
                        assert_paint_settles(hwnd, "about-scroll");
                        let line = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
                        if command == SB_TOP { assert_eq!(line, 0); }
                        if command == SB_BOTTOM { assert!(line > 0); }
                    }
                    native_dialogs::set_ctrl_text(hwnd, input, &original);
                    let text = native_dialogs::get_ctrl_text(hwnd, input);
                    SendMessageW(edit, WM_CHAR, b'X' as usize, 0);
                    assert_eq!(native_dialogs::get_ctrl_text(hwnd, input), text);
                } else {
                    native_dialogs::set_ctrl_text(hwnd, input, "中文😀输入");
                    SendMessageW(edit, EM_SETSEL, 2, 4);
                    SendMessageW(edit, EM_REPLACESEL, 1, to_wide("替换").as_ptr() as isize);
                    assert_eq!(native_dialogs::get_ctrl_text(hwnd, input), "中文替换输入");
                    assert_ne!(SendMessageW(edit, WM_UNDO, 0, 0), 0);
                    assert_eq!(native_dialogs::get_ctrl_text(hwnd, input), "中文😀输入");
                    SendMessageW(edit, WM_CHAR, 1, 0);
                    let (mut start, mut end) = (0u32, 0u32);
                    SendMessageW(edit, EM_GETSEL, &mut start as *mut _ as usize, &mut end as *mut _ as isize);
                    assert_eq!((start, end), (0, 6), "{name}: Ctrl+A 应全选");
                }
            }
            if name == "shortcut" {
                assert_eq!(IsWindowVisible(GetDlgItem(hwnd, native_dialogs::ID_EDIT_KIND)), 0);
                for (index, kind) in [targets::TargetKind::File, targets::TargetKind::Folder,
                    targets::TargetKind::System, targets::TargetKind::Web].into_iter().enumerate() {
                    SendMessageW(hwnd, WM_COMMAND, (1460 + index) as usize, GetDlgItem(hwnd, 1460 + index as i32));
                    assert_eq!(native_dialogs::edit_target_kind(hwnd), kind);
                    assert_eq!(IsWindowVisible(GetDlgItem(hwnd, 1464)) != 0, index < 2);
                }
                native_dialogs::select_edit_target_kind(hwnd, targets::TargetKind::File);
                capture(hwnd, &shots.join("shortcut-types.png"));
                native_dialogs::switch_edit_tab_visibility(hwnd, 1);
                assert_eq!(IsWindowVisible(GetDlgItem(hwnd, 1460)), 0);
                native_dialogs::switch_edit_tab_visibility(hwnd, 0);
                native_dialogs::update_edit_target_controls(hwnd);
                assert_ne!(IsWindowVisible(GetDlgItem(hwnd, 1460)), 0);
                assert_eq!(IsWindowVisible(GetDlgItem(hwnd, native_dialogs::ID_EDIT_KIND)), 0);
                assert_paint_settles(hwnd, "shortcut-types");
            }
            if name == "settings" {
                for page in 0..advanced::PAGES.len() {
                    advanced_dialog::select_page(hwnd, page);
                    assert_paint_settles(hwnd, &format!("settings-{page}"));
                    RedrawWindow(hwnd, ptr::null(), 0, RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN | RDW_ERASE);
                    capture(hwnd, &shots.join(format!("settings-{page}.png")));
                    if page==5 {
                        assert_eq!(native_dialogs::get_ctrl_text(hwnd,2600),"启动程序时自动检查升级");
                        assert_eq!(native_dialogs::get_ctrl_text(hwnd,2601),"发现可升级时安静地升级（不提示）");
                        assert_ne!(IsWindowVisible(GetDlgItem(hwnd,2600)),0);
                        SendMessageW(GetDlgItem(hwnd,2600),BM_SETCHECK,1,0);
                        SendMessageW(GetDlgItem(hwnd,2601),BM_SETCHECK,1,0);
                        let draft=advanced_dialog::read(hwnd,advanced::AdvancedSettings::default(),&[]).unwrap().0;
                        assert!(draft.enabled(Setting::CheckUpdates));
                        assert!(draft.enabled(Setting::AutoInstallUpdates));
                        advanced_dialog::reset_page(hwnd);
                        assert_eq!(SendMessageW(GetDlgItem(hwnd,2600),BM_GETCHECK,0,0),0);
                        assert_eq!(SendMessageW(GetDlgItem(hwnd,2601),BM_GETCHECK,0,0),0);
                    }
                }
            }
            if name == "shortcut" {
                for index in [1, 0] {
                    SendMessageW(GetDlgItem(hwnd, native_dialogs::ID_EDIT_TAB), TCM_SETCURSEL, index, 0);
                    let header = NMHDR { hwndFrom: GetDlgItem(hwnd, native_dialogs::ID_EDIT_TAB),
                        idFrom: native_dialogs::ID_EDIT_TAB as usize, code: TCN_SELCHANGE };
                    SendMessageW(hwnd, WM_NOTIFY, header.idFrom, &header as *const _ as LPARAM);
                    assert_paint_settles(hwnd, &format!("shortcut-tab-{index}"));
                    capture(hwnd, &shots.join(format!("shortcut-tab-{index}.png")));
                }
                APP_STATE.with(|cell| {
                    let mut guard = cell.try_borrow_mut().unwrap();
                    let ActiveModal::EditShortcut(ed) = &mut guard.as_mut().unwrap().modal else { unreachable!() };
                    ed.pending_icon_16 = Some(skin_assets::RgbaSurface::from_pixels(
                        16, 16, vec![[17, 128, 240, 255]; 256]));
                });
                native_dialogs::refresh_edit_icons(hwnd);
                assert_paint_settles(hwnd, "shortcut-icon-change");
                let preview = shots.join("shortcut-icon-change.png");
                capture(hwnd, &preview);
                let mut bounds: RECT = std::mem::zeroed();
                GetWindowRect(GetDlgItem(hwnd, native_dialogs::ID_EDIT_ICON_PREVIEW), &mut bounds);
                MapWindowPoints(0, hwnd, &mut bounds as *mut RECT as *mut POINT, 2);
                assert_eq!(image::open(preview).unwrap().to_rgb8().get_pixel(
                    ((bounds.left + bounds.right) / 2) as u32,
                    ((bounds.top + bounds.bottom) / 2) as u32).0,
                    [17, 128, 240], "图标变化应刷新预览，且不依赖父窗口循环重绘");
            }
            let button = GetDlgItem(hwnd, IDCANCEL);
            assert_ne!(button, 0);
            if name == "about" {
                let mut original: RECT = std::mem::zeroed();
                GetWindowRect(hwnd, &mut original);
                for percent in [80, 125, 100] {
                    SetWindowPos(hwnd, 0, original.left + percent, original.top,
                        (original.right - original.left) * percent / 100,
                        (original.bottom - original.top) * percent / 100,
                        SWP_NOZORDER | SWP_NOACTIVATE);
                    let mut client: RECT = std::mem::zeroed();
                    let mut button_rect: RECT = std::mem::zeroed();
                    GetClientRect(hwnd, &mut client);
                    GetWindowRect(button, &mut button_rect);
                    MapWindowPoints(0, hwnd, &mut button_rect as *mut RECT as *mut POINT, 2);
                    assert!(button_rect.right <= client.right - 15,
                        "关于窗口缩放至 {percent}% 时关闭按钮不得被手柄遮挡");
                }
                capture_window(hwnd, &shots.join("about-frame.png"), false);
            }
            assert_ne!(GetWindowLongW(button, GWL_STYLE) as u32 & 0xf, BS_OWNERDRAW as u32);
            RedrawWindow(hwnd, ptr::null(), 0, RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN | RDW_ERASE);
            capture(hwnd, &shots.join(format!("{name}.png")));
            SendMessageW(button, BM_CLICK, 0, 0);
            assert_eq!(IsWindow(hwnd), 0, "取消按钮应关闭窗口");
        }
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}
thread_local! {
    static ACTIVE:Cell<bool>=const{Cell::new(false)};
    static STEPS:RefCell<VecDeque<Step>>=RefCell::new(VecDeque::new());
}

#[test]
fn other_native_pages_paint_settles_when_requested() {
    let Some(base) = std::env::var_os("KSTART_PAINT_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let shots = base.join("paint-shots");
    fs::create_dir_all(&shots).unwrap();
    let app = AppState::new(base, ActivePopupMenu::None).unwrap();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    enable(true);
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES | ICC_DATE_CLASSES,
        });
        queue(|hwnd| {
            assert_paint_settles(hwnd, "hotkeys");
            SendMessageW(hwnd, WM_COMMAND, 1302, 0); // 添加热键。
            SendMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        let shot = shots.join("hotkey-editor.png");
        queue(move |hwnd| {
            assert_paint_settles(hwnd, "hotkey-editor");
            capture(hwnd, &shot);
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        hotkey_dialog::open(None);
        let manager = hotkey_dialog::manager_window();
        assert_ne!(manager, 0);
        assert_paint_settles(manager, "等待热键管理与编辑器关闭");
        assert_eq!(IsWindow(manager), 0);
        let shot = shots.join("system-picker.png");
        queue(move |hwnd| {
            assert_paint_settles(hwnd, "system-picker");
            capture(hwnd, &shot);
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        hotkey_dialog::choose_system(0);
        queue(|hwnd| {
            assert_paint_settles(hwnd, "plan-manager");
            SendMessageW(hwnd, WM_COMMAND, 1702, 0); // 添加计划。
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        queue(|hwnd| {
            assert_paint_settles(hwnd, "plan-editor");
            SendMessageW(hwnd, WM_COMMAND, 1714, 0); // 批处理编辑。
            SendMessageW(hwnd, WM_COMMAND, 1715, 0); // 提醒设置。
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        let shot = shots.join("plan-batch.png");
        queue(move |hwnd| {
            assert_paint_settles(hwnd, "plan-batch");
            capture(hwnd, &shot);
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        queue(|hwnd| {
            assert_paint_settles(hwnd, "plan-reminder-settings");
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        schedule_dialog::open(None);
        queue(|hwnd| {
            assert_paint_settles(hwnd, "create-column");
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        column_dialog::create_column(0, 0);
    }
    assert!(STEPS.with(|steps| steps.borrow().is_empty()), "所有弹窗检查均应完成");
    enable(false);
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}
pub(crate) fn enable(value: bool) { ACTIVE.with(|active| active.set(value)); }
pub fn active() -> bool {
    ACTIVE.with(Cell::get)
}
pub unsafe fn arm(hwnd: HWND) {
    if active() {
        SetTimer(hwnd, TIMER, 30, None);
    }
}
pub unsafe fn step(hwnd: HWND, id: usize) -> bool {
    if id != TIMER {
        return false;
    }
    KillTimer(hwnd, TIMER);
    let next = STEPS.with(|steps| steps.try_borrow_mut().unwrap().pop_front());
    if let Some(next) = next {
        next(hwnd);
    } else {
        PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
    }
    true
}
pub(crate) fn queue(step: impl FnOnce(HWND) + 'static) {
    STEPS.with(|steps| steps.try_borrow_mut().unwrap().push_back(Box::new(step)));
}

pub(crate) unsafe fn capture(hwnd: HWND, path: &Path) {
    capture_window(hwnd, path, true);
}
pub(crate) unsafe fn capture_full(hwnd: HWND, path: &Path) {
    capture_window(hwnd, path, false);
}
unsafe fn capture_window(hwnd: HWND, path: &Path, client_only: bool) {
    let mut rect: RECT = std::mem::zeroed();
    if client_only { GetClientRect(hwnd, &mut rect); }
    else { GetWindowRect(hwnd, &mut rect); }
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let dc = CreateCompatibleDC(0);
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: w,
        biHeight: -h,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..std::mem::zeroed()
    };
    let mut bits = ptr::null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, 0, 0);
    assert_ne!(bitmap, 0);
    let old = SelectObject(dc, bitmap);
    assert_ne!(PrintWindow(hwnd, dc, u32::from(client_only)), 0);
    GdiFlush();
    let pixels = std::slice::from_raw_parts(bits as *const u32, (w * h) as usize).to_vec();
    SelectObject(dc, old);
    DeleteObject(bitmap);
    DeleteDC(dc);
    save_bgra_to_png(w as u32, h as u32, pixels, path).unwrap();
}
unsafe fn tab(hwnd: HWND, index: usize) {
    let control = GetDlgItem(hwnd, 1800);
    SendMessageW(control, TCM_SETCURSEL, index, 0);
    let header = NMHDR {
        hwndFrom: control,
        idFrom: 1800,
        code: TCN_SELCHANGE,
    };
    SendMessageW(hwnd, WM_NOTIFY, 1800, &header as *const _ as isize);
}

#[test]
fn native_column_and_skin_workflows_when_requested() {
    let Some(base) = std::env::var_os("KSTART_UI_BASE") else {
        return;
    };
    let base = PathBuf::from(base);
    let shots = PathBuf::from(std::env::var_os("KSTART_UI_SHOTS").expect("缺少截图目录"));
    fs::create_dir_all(&shots).unwrap();
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    let template = app.categories[0].groups[0].items[0].clone();
    app.categories[0].groups[0].items = (0..17)
        .map(|index| {
            let mut item = template.clone();
            item.id = format!("sc_{}", index + 100);
            item.name = format!("软件{:02}", 17 - index);
            item.target_kind = targets::TargetKind::File;
            item.target_path = format!(r"D:\soft\App{index}\app.exe");
            item.work_dir = format!(r"D:\soft\App{index}");
            item.icon_key = item.target_path.clone();
            item.column_added_at = 1000 + index;
            item.minimize_on_run = false;
            item
        })
        .collect();
    app.persist_data();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    ACTIVE.with(|value| value.set(true));
    unsafe {
        let icc = INITCOMMONCONTROLSEX {
            dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES,
        };
        InitCommonControlsEx(&icc);
        let shot = shots.join("column-rename-native.png");
        queue(move |hwnd| {
            native_dialogs::set_ctrl_text(hwnd, 1820, "办公软件");
            assert_eq!(native_dialogs::get_ctrl_text(hwnd, 1820), "办公软件");
            capture(hwnd, &shot);
            PostMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
        });
        column_dialog::open(0, 0, 0, column_dialog::Action::Rename);
        APP_STATE.with(|cell| {
            assert_eq!(
                cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups[0].title,
                "办公软件"
            )
        });
        let shot = shots.join("column-sort-native.png");
        queue(move |hwnd| {
            assert_paint_settles(hwnd, "快捷方式排序");
            capture(hwnd, &shot);
            SendMessageW(GetDlgItem(hwnd, 1832), BM_CLICK, 0, 0);
            SendMessageW(GetDlgItem(hwnd, 1834), BM_CLICK, 0, 0);
            assert_eq!(SendMessageW(GetDlgItem(hwnd, 1832), BM_GETCHECK, 0, 0), 1);
            assert_eq!(SendMessageW(GetDlgItem(hwnd, 1834), BM_GETCHECK, 0, 0), 1);
            PostMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
        });
        column_dialog::open(0, 0, 0, column_dialog::Action::Sort);
        let sort_image = image::open(shots.join("column-sort-native.png")).unwrap().to_rgb8();
        let face = *sort_image.get_pixel(10, 65);
        assert_eq!(*sort_image.get_pixel(25, 65), face, "排序依据分组的填充色应和窗口一致");
        assert_eq!(*sort_image.get_pixel(25, 135), face, "排序方向分组的填充色应和窗口一致");
        APP_STATE.with(|cell| {
            assert_eq!(
                cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups[0].items[0]
                    .column_added_at,
                1016
            )
        });
        let root = base.clone();
        let directory = shots.clone();
        queue(move |hwnd| {
            capture(hwnd, &directory.join("column-batch-native.png"));
            SendMessageW(hwnd, WM_COMMAND, 1806, 0);
            assert_eq!(
                SendMessageW(GetDlgItem(hwnd, 1801), LVM_GETSELECTEDCOUNT, 0, 0),
                17
            );
            SendMessageW(hwnd, WM_COMMAND, 1805, 0);
            APP_STATE.with(|cell| {
                assert!(
                    cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups[0]
                        .items
                        .iter()
                        .all(|item| item.minimize_on_run)
                )
            });
            SendMessageW(hwnd, WM_COMMAND, 1806, 0);
            SendMessageW(hwnd, WM_COMMAND, 1803, 0);
            APP_STATE.with(|cell| {
                assert!(
                    cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups[0]
                        .items
                        .iter()
                        .all(|item| item.target_path.starts_with(r"E:\Apps\"))
                )
            });
            tab(hwnd, 1);
            capture(hwnd, &directory.join("column-export-native.png"));
            tab(hwnd, 2);
            assert_paint_settles(hwnd, "导入快捷方式页");
            let import_shot = directory.join("column-import-native.png");
            capture(hwnd, &import_shot);
            let import = root.join("import");
            fs::create_dir_all(import.join("nested")).unwrap();
            fs::write(
                import.join("one.url"),
                "[InternetShortcut]\r\nURL=https://example.com/one\r\n",
            )
            .unwrap();
            fs::write(
                import.join("nested/two.url"),
                "[InternetShortcut]\r\nURL=https://example.com/two\r\n",
            )
            .unwrap();
            native_dialogs::set_ctrl_text(hwnd, 1810, &import.to_string_lossy());
            SendMessageW(hwnd, WM_COMMAND, 1813, 0);
            let deadline = Instant::now() + Duration::from_secs(5);
            while native_dialogs::get_ctrl_text(hwnd, 1813) != "开始(&S)"
                && Instant::now() < deadline
            {
                let mut message: MSG = std::mem::zeroed();
                while PeekMessageW(&mut message, 0, 0, 0, PM_REMOVE) != 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            assert_eq!(
                SendMessageW(GetDlgItem(hwnd, 1801), LVM_GETITEMCOUNT, 0, 0),
                2
            );
            capture(hwnd, &directory.join("column-import-results-native.png"));
            SendMessageW(hwnd, WM_COMMAND, 1806, 0);
            SendMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
            let store = AppDataStore::load(&root);
            let web: Vec<_> = store
                .shortcuts
                .iter()
                .filter(|item| item.target_kind == Some(targets::TargetKind::Web))
                .collect();
            assert_eq!(web.len(), 2);
            assert!(web.iter().all(|item| item.column_added_at > 1016));
            PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
        });
        queue(|hwnd| {
            SendMessageW(GetDlgItem(hwnd, 1835), BM_CLICK, 0, 0);
            PostMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
        });
        queue(|hwnd| {
            native_dialogs::set_ctrl_text(hwnd, 1821, r"D:\soft");
            native_dialogs::set_ctrl_text(hwnd, 1822, r"E:\Apps");
            PostMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
        });
        column_dialog::open(0, 0, 0, column_dialog::Action::Batch);
        let preview = image::open(shots.join("column-import-native.png")).unwrap().to_rgb8();
        for (x, y) in [(44, 61), (155, 67), (150, 107), (150, 154), (150, 202)] {
            assert_eq!(preview.get_pixel(x, y), preview.get_pixel(34, y),
                "导入页控件背景必须和同一行的页签背景一致：({x}, {y})");
        }
        APP_STATE.with(|cell| {
            cell.try_borrow_mut().unwrap().as_mut().unwrap().modal = ActiveModal::SkinManager
        });
        let class = to_wide(NATIVE_MODAL_CLASS_NAME);
        let instance = GetModuleHandleW(ptr::null());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(native_modal_wnd_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
        let mut bounds = RECT {
            right: 760,
            bottom: 680,
            ..std::mem::zeroed()
        };
        AdjustWindowRectEx(&mut bounds, style, 0, 0);
        let skin = CreateWindowExW(
            0,
            class.as_ptr(),
            to_wide("皮肤管理器").as_ptr(),
            style,
            0,
            0,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            0,
            0,
            instance,
            ptr::null(),
        );
        assert_ne!(skin, 0);
        dialog_layout::install(skin, false);
        skin_manager::arrange(skin, 760, 680, 194);
        ShowWindow(skin, SW_SHOWNOACTIVATE);
        RedrawWindow(
            skin,
            ptr::null(),
            0,
            RDW_INVALIDATE | RDW_UPDATENOW | RDW_ALLCHILDREN | RDW_ERASE,
        );
        capture(skin, &shots.join("skin-local-native.png"));
        let list = GetDlgItem(skin, native_dialogs::ID_SKIN_LIST);
        // 构造足够多的列表行，使滚动验收不依赖安装的皮肤数量。
        for index in 0..60 {
            SendMessageW(list, LB_ADDSTRING, 0, to_wide(&format!("滚动验证皮肤 {index}")).as_ptr() as isize);
        }
        let top = SendMessageW(list, LB_GETTOPINDEX, 0, 0);
        SendMessageW(list, WM_MOUSEWHEEL, ((-120i16) as u16 as usize) << 16, 0);
        assert!(
            SendMessageW(list, LB_GETTOPINDEX, 0, 0) > top,
            "皮肤列表应支持滚轮滚动"
        );
        assert_ne!(GetWindowLongW(list, GWL_STYLE) as u32 & WS_VSCROLL, 0,
            "皮肤列表应使用控件自带的原生滚动条");
        assert_eq!(GetDlgItem(skin, 1007), 0, "不应再叠加独立滚动条");
        let top = SendMessageW(list, LB_GETTOPINDEX, 0, 0);
        SendMessageW(list, WM_VSCROLL, SB_LINEDOWN as usize, 0);
        assert!(SendMessageW(list, LB_GETTOPINDEX, 0, 0) > top,
            "原生滚动条下箭头应滚动列表");
        // 只滚动列表不能重画右侧预览，也不能改变选中皮肤。
        {
            use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass, RemoveWindowSubclass};
            unsafe extern "system" fn count_preview(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, data: usize) -> LRESULT {
                if msg == WM_DRAWITEM && lp != 0 && (*(lp as *const DRAWITEMSTRUCT)).CtlID == skin_manager::PREVIEW as u32 {
                    let count = &*(data as *const Cell<usize>);
                    count.set(count.get()+1);
                }
                DefSubclassProc(hwnd, msg, wp, lp)
            }
            RedrawWindow(skin, ptr::null(), 0, RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_UPDATENOW);
            let count = Cell::new(0usize);
            let selected = SendMessageW(list, LB_GETCURSEL, 0, 0);
            SetWindowSubclass(skin, Some(count_preview), 0x4b535052, &count as *const _ as usize);
            for _ in 0..32 {
                SendMessageW(list, WM_VSCROLL, SB_LINEDOWN as usize, 0);
                UpdateWindow(list);
            }
            RemoveWindowSubclass(skin, Some(count_preview), 0x4b535052);
            assert_eq!(count.get(), 0, "滚动列表不应重绘未变化的皮肤预览");
            assert_eq!(SendMessageW(list, LB_GETCURSEL, 0, 0), selected, "滚动不能切换选中的皮肤");
        }
        let tab = GetDlgItem(skin, skin_manager::TAB);
        SendMessageW(tab, TCM_SETCURSEL, 1, 0);
        let header = NMHDR {
            hwndFrom: tab,
            idFrom: skin_manager::TAB as usize,
            code: TCN_SELCHANGE,
        };
        SendMessageW(skin, WM_NOTIFY, header.idFrom, &header as *const _ as isize);
        capture(skin, &shots.join("skin-network-native.png"));
        skin_manager::arrange(skin, 608, 544, 384);
        for id in [
            native_dialogs::ID_SKIN_APPLY,
            skin_manager::DELETE,
            IDCANCEL,
        ] {
            let mut rect: RECT = std::mem::zeroed();
            GetWindowRect(GetDlgItem(skin, id), &mut rect);
            MapWindowPoints(0, skin, &mut rect as *mut RECT as *mut POINT, 2);
            assert!(
                rect.left >= 12 && rect.right <= 608 - 18 && rect.bottom <= 544 - 14,
                "右侧按钮应保持在缩小后的右栏范围内"
            );
        }
        DestroyWindow(skin);
    }
    ACTIVE.with(|value| value.set(false));
    APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().take());
}

#[test]
fn deleting_last_column_confirms_and_keeps_original_files_when_requested() {
    let Some(base)=std::env::var_os("KSTART_COLUMN_DELETE_UI_BASE")else{return;};
    let base=PathBuf::from(base);let shots=base.join("shots");fs::create_dir_all(&shots).unwrap();
    let original=base.join("original-file.txt");fs::write(&original,"保留原文件").unwrap();
    let mut app=AppState::new(base.clone(),ActivePopupMenu::None).unwrap();
    app.categories[0].groups.truncate(1);app.categories[0].active_group_index=0;
    let mut item=app.categories[0].groups[0].items[0].clone();item.id="sc_delete_column_test".into();item.target_path=original.to_string_lossy().into_owned();item.icon_key=item.target_path.clone();item.custom_icon_16=None;
    app.categories[0].groups[0].items=vec![item];app.selected_shortcuts.insert(0);app.persist_data();
    let category_id=app.categories[0].id.clone();let other_count=app.categories[1].groups.len();
    let data_before=fs::read(base.join("user/data.json")).unwrap();
    let index=build_context_menu_items().iter().position(|item|matches!(item.action,ContextMenuAction::DeleteColumn)).unwrap();
    let (_,request)=handle_context_menu_action(&mut app,index);assert!(matches!(request,DeferredDialogRequest::DeleteColumn(0,0)));assert_eq!(app.categories[0].groups.len(),1);
    APP_STATE.with(|cell|*cell.try_borrow_mut().unwrap()=Some(app));enable(true);
    unsafe{
        let controls=INITCOMMONCONTROLSEX{dwSize:std::mem::size_of::<INITCOMMONCONTROLSEX>()as u32,dwICC:ICC_LISTVIEW_CLASSES};InitCommonControlsEx(&controls);
        let data_path=base.join("user/data.json");
        queue(move|hwnd|{arm(hwnd);confirm_delete_column(hwnd,0,0);assert_eq!(fs::read(&data_path).unwrap(),data_before);APP_STATE.with(|cell|assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().categories[0].groups.len(),1));arm(hwnd);});
        let shot=shots.join("column-delete-confirm.png");queue(move|hwnd|{
            let confirm=GetLastActivePopup(hwnd);assert_ne!(confirm,hwnd);assert_ne!(IsWindowVisible(confirm),0);
            let mut child=FindWindowExW(confirm,0,to_wide("Static").as_ptr(),ptr::null());let mut found=false;
            while child!=0 {let mut text=[0u16;512];let length=GetWindowTextW(child,text.as_mut_ptr(),text.len()as i32);let text=String::from_utf16_lossy(&text[..length.max(0)as usize]);if text.contains("确定删除栏目")&&text.contains("原文件不受影响"){found=true;}child=FindWindowExW(confirm,child,to_wide("Static").as_ptr(),ptr::null());}
            assert!(found,"确认框应说明删除对象及保留原文件");
            RedrawWindow(confirm,ptr::null(),0,RDW_INVALIDATE|RDW_UPDATENOW|RDW_ALLCHILDREN);capture(confirm,&shot);SendMessageW(confirm,WM_COMMAND,IDNO as usize,0);
        });
        queue(|hwnd|{arm(hwnd);confirm_delete_column(hwnd,0,0);APP_STATE.with(|cell|{let guard=cell.try_borrow().unwrap();let app=guard.as_ref().unwrap();assert!(app.categories[0].groups.is_empty());assert!(app.selected_shortcuts.is_empty());assert_eq!(app.categories[0].active_group_index,0);assert!(renderer::shortcut_grid(&app.skin_cfg,app.user_cfg.window_width,app.user_cfg.window_height,&app.categories[0],&app.user_cfg.advanced).is_none());});arm(hwnd);});
        queue(|hwnd|{let confirm=GetLastActivePopup(hwnd);assert_ne!(confirm,hwnd);SendMessageW(confirm,WM_COMMAND,IDYES as usize,0);});
        queue(|hwnd|{SendMessageW(hwnd,WM_COMMAND,IDCANCEL as usize,0);});
        column_dialog::open(0,0,0,column_dialog::Action::Rename);
    }
    enable(false);
    assert!(original.is_file());
    let saved=AppDataStore::load(&base);assert!(!saved.columns.iter().any(|column|column.category_id==category_id));assert!(!saved.shortcuts.iter().any(|item|item.category_id==category_id));
    let tree=saved.build_runtime_tree(&base,&Default::default(),&Default::default());assert!(tree[0].groups.is_empty());assert_eq!(tree[1].groups.len(),other_count);
    APP_STATE.with(|cell|{
        let mut guard=cell.try_borrow_mut().unwrap();let app=guard.as_mut().unwrap();
        let _draft=app.make_new_shortcut_modal(0,0,"取消的新建".into(),String::new(),String::new(),None,"");assert!(app.categories[0].groups.is_empty());
        app.add_dropped_files(vec![advanced_runtime::DroppedFile{name:"原文件".into(),target:original.to_string_lossy().into_owned(),args:String::new(),work_dir:String::new(),icon:None,icon_source:original.to_string_lossy().into_owned()}]);
        assert_eq!(app.categories[0].groups.len(),1);assert_eq!(app.categories[0].groups[0].items.len(),1);
        let ids=app.categories.iter().flat_map(|cat|&cat.groups).map(|column|&column.id).collect::<HashSet<_>>();assert_eq!(ids.len(),app.categories.iter().map(|cat|cat.groups.len()).sum::<usize>());
    });
    assert_eq!(AppDataStore::load(&base).shortcuts.iter().filter(|item|item.category_id==category_id).count(),1);
    assert!(!base.join("user/icons").exists());assert!(!base.join("user/icon-cache").exists());
    APP_STATE.with(|cell|{cell.try_borrow_mut().unwrap().take();});
}

#[test]
fn main_menu_update_and_tooltip_defaults_when_requested() {
    let Some(base) = std::env::var_os("KSTART_MENU_UPDATE_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    assert!(!base.join("user/config.ini").exists());
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    assert_eq!(app.user_cfg.advanced.number(Setting::Tooltips), 0);
    for selected in [1, 2] {
        let mut saved = app.user_cfg.clone();
        saved.advanced.set(Setting::Tooltips, selected.to_string());
        saved.try_save(&base).unwrap();
        assert_eq!(UserConfig::load(&base).advanced.number(Setting::Tooltips), selected);
    }
    app.user_cfg.advanced.set(Setting::Tooltips, "0".into());
    app.user_cfg.startup_lock = false;
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let class = to_wide("KStartMenuUpdateRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc), hInstance: instance,
            lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc), hInstance: instance,
            lpszClassName: native.as_ptr(), ..std::mem::zeroed() });
        popup::register(instance);
        let main = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
            100, 100, 446, 680, 0, 0, instance, ptr::null());
        assert_ne!(main, 0);
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        ShowWindow(main, SW_SHOWNOACTIVATE);
        show_centered_modal(ActiveModal::About);
        let about = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        assert_ne!(about, 0);
        let update_class = to_wide("KStartUpdateDialogClass");
        assert_eq!(FindWindowW(update_class.as_ptr(), ptr::null()), 0, "不能操作用户已打开的升级窗口");
        let items = build_popup_menu_items(false, false, false, true, true);
        assert_eq!(items[0].label, "总在最上(&T)");
        assert_eq!(items[1].action, MenuAction::TogglePinToDesktop);
        assert!(!UserConfig::load(&base).always_on_top);
        let open_menu = || {
            APP_STATE.with_borrow_mut(|state| state.as_mut().unwrap().popup_menu = ActivePopupMenu::MainMenu);
            popup::sync(main);
            unsafe extern "system" fn find_popup(hwnd: HWND, value: LPARAM) -> i32 {
                if popup::is_popup_window(hwnd) { *(value as *mut HWND) = hwnd; return 0; }
                1
            }
            let mut menu = 0;
            EnumThreadWindows(windows_sys::Win32::System::Threading::GetCurrentThreadId(),
                Some(find_popup), &mut menu as *mut HWND as LPARAM);
            assert_ne!(menu, 0);
            menu
        };
        let topmost = |hwnd| GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
        assert!(!topmost(main));
        let menu = open_menu();
        SendMessageW(menu, WM_LBUTTONUP, 0, 10 | (14 << 16));
        assert!(topmost(main));
        assert_ordinary_window(about, "开启主窗口置顶前打开的关于窗口");
        let saved = UserConfig::load(&base);
        assert!(saved.always_on_top);
        assert!(!saved.pin_to_desktop, "菜单第一项不能误触发钉在桌面");
        let reopened_class = to_wide("KStartReopenedWindowRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(DefWindowProcW), hInstance: instance,
            lpszClassName: reopened_class.as_ptr(), ..std::mem::zeroed() });
        let reopened = CreateWindowExW(main_window_ex_style(saved.always_on_top),
            reopened_class.as_ptr(), ptr::null(), WS_POPUP,
            0, 0, 40, 40, 0, 0, instance, ptr::null());
        assert_ne!(reopened, 0);
        assert!(topmost(reopened), "重新创建主窗口时应恢复保存的置顶状态");
        DestroyWindow(reopened);
        let index = items.iter().position(|item| item.action == MenuAction::CheckUpdates).unwrap();
        assert_eq!(items[index].label, "检查升级(&U)");
        assert_eq!(items[index + 1].action, MenuAction::AboutApp);
        let mut update = 0;
        for round in 0..2 {
            let menu = open_menu();
            assert_paint_settles(menu, "新增检查升级的主菜单");
            if round == 0 { capture_full(menu, &base.join("menu-update.png")); }
            let position = (10usize | (((2 + index as i32 * 24) as usize) << 16)) as isize;
            SendMessageW(menu, WM_LBUTTONUP, 0, position);
            let opened = FindWindowW(update_class.as_ptr(), ptr::null());
            assert_ne!(opened, 0, "菜单必须打开升级弹窗");
            assert_eq!(GetWindow(opened, GW_OWNER), 0);
            assert_eq!(GetWindowLongW(opened, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST, 0);
            if round == 1 { assert_eq!(opened, update, "重复入口必须复用窗口"); }
            update = opened;
            assert_ne!(IsWindow(about), 0);
            assert!(APP_STATE.with(|cell| matches!(cell.try_borrow().unwrap().as_ref().unwrap().modal, ActiveModal::About)));
        }
        assert_paint_settles(update, "主菜单打开的升级窗口");
        capture_full(update, &base.join("menu-update-dialog.png"));
        SendMessageW(update, WM_CLOSE, 0, 0);
        assert_ne!(IsWindow(about), 0);
        show_centered_modal(ActiveModal::Advanced(advanced::AdvancedSettings::default()));
        let settings = APP_STATE.with_borrow(|state| state.as_ref().unwrap().modal_hwnd);
        assert_ordinary_window(settings, "主窗口置顶后打开的高级设置");
        SendMessageW(settings, WM_CLOSE, 0, 0);
        let menu = open_menu();
        SendMessageW(menu, WM_LBUTTONUP, 0, 10 | (14 << 16));
        assert_ordinary_window(main, "关闭置顶后的主窗口");
        assert!(!UserConfig::load(&base).always_on_top);
        let menu = open_menu();
        capture_full(menu, &base.join("menu-topmost-off.png"));
        popup::dismiss(main);
        SendMessageW(about, WM_CLOSE, 0, 0);
        DestroyWindow(main);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

#[test]
fn all_dialogs_close_without_activating_main_when_requested() {
    let Some(base) = std::env::var_os("KSTART_DIALOG_CLOSE_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    fs::create_dir_all(base.join("dialog-close-shots")).unwrap();
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    app.user_cfg.startup_lock = false;
    app.user_cfg.advanced.set(Setting::FocusOnHover, "1".into());
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    enable(true);
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES | ICC_LINK_CLASS });
        let instance = GetModuleHandleW(ptr::null());
        let class = to_wide("KStartAllDialogsCloseRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc), hInstance: instance,
            lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let main = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
            40, 60, 350, 500, 0, 0, instance, ptr::null());
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        for name in ["system", "web", "hotkeys", "schedule", "column", "rename", "fonts", "spacing", "view", "file", "folder"] {
            for state in ["expanded", "hidden", "minimized", "disabled", "docked"] {
                for command in [IDCANCEL, 0] {
                    prepare_close_state(main, state);
                    let before = close_main_snapshot(main);
                    let shot = base.join(format!("dialog-close-shots/{name}-{command}.png"));
                    queue(move |hwnd| {
                        foreground_for_close_test(hwnd);
                        if state == "expanded" {
                            assert_paint_settles(hwnd, name);
                            capture_full(hwnd, &shot);
                        }
                        let (message, wparam) = if command == 0 { (WM_CLOSE, 0) }
                            else { (WM_COMMAND, command as usize) };
                        if name == "hotkeys" { SendMessageW(hwnd, message, wparam, 0); }
                        else { PostMessageW(hwnd, message, wparam, 0); }
                    });
                    let timer = if matches!(name, "file" | "folder") {
                        SetTimer(0, 0, 40, Some(step_system_dialog))
                    } else { 0 };
                    match name {
                        "file" => { assert!(pick_file_dialog(main, "选择文件焦点回归", &[("所有文件", "*.*")]).is_none()); }
                        "folder" => { assert!(pick_folder_dialog(main, "选择目录焦点回归").is_none()); }
                        "system" => hotkey_dialog::add_system_shortcuts(main, 0, 0),
                        "web" => { assert!(web_link_dialog::show(main, base.clone()).is_none()); }
                        "hotkeys" => {
                            hotkey_dialog::open(None);
                            let hwnd = hotkey_dialog::manager_window();
                            assert_ne!(hwnd, 0);
                            assert_eq!(close_main_snapshot(main), before, "打开热键管理不能禁用主窗口");
                            SendMessageW(hwnd, WM_TIMER, TIMER, 0);
                            assert_eq!(IsWindow(hwnd), 0);
                        }
                        "schedule" => schedule_dialog::open(None),
                        "column" => column_dialog::create_column(main, 0),
                        "rename" => column_dialog::open(main, 0, 0, column_dialog::Action::Rename),
                        "fonts" => { advanced_prompt::fonts(main, &UserConfig::default().advanced.fonts); }
                        "spacing" => { advanced_prompt::spacing(main, [0; 5], 0, None); }
                        "view" => header_menu::run_column(main, 0, 0, header_menu::ColumnAction::SpecificView),
                        _ => unreachable!(),
                    }
                    if timer != 0 { KillTimer(0, timer); }
                    assert!(STEPS.with(|steps| steps.borrow().is_empty()), "{name}: 弹窗必须实际打开");
                    assert_ne!(GetForegroundWindow(), main, "{name}/{command}: 关闭不能激活主窗口");
                    assert_eq!(close_main_snapshot(main), before, "{name}/{state}: 主窗口状态保持");
                    advanced_window::tick(main);
                    assert_ne!(GetForegroundWindow(), main, "{name}: 关闭后鼠标采样不能抢焦点");
                    eprintln!("{name}/{state}/{command}: 关闭保持主窗口状态");
                }
            }
        }
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc), hInstance: instance,
            lpszClassName: native.as_ptr(), ..std::mem::zeroed() });
        let modal = to_wide(MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(modal_wnd_proc), hInstance: instance,
            lpszClassName: modal.as_ptr(), ..std::mem::zeroed() });
        enable(false);
        for name in ["about", "advanced", "skins", "categories", "columns", "recent", "shortcut", "search", "update", "reminder"] {
            for state in ["expanded", "hidden", "minimized", "disabled", "docked"] {
                for command in [IDCANCEL, 0] {
                    prepare_close_state(main, "expanded");
                    let settings = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().user_cfg.advanced.clone());
                    let hwnd = match name {
                        "update" => {
                            update::create_window(main, false, false, false);
                            FindWindowW(to_wide("KStartUpdateDialogClass").as_ptr(), ptr::null())
                        }
                        "reminder" => schedule_reminder::show(main, &base, "关闭焦点回归", "提醒关闭后主窗口保持原状态", schedule::ReminderOptions::default()).unwrap(),
                        _ => {
                            let modal = match name {
                                "about" => ActiveModal::About,
                                "advanced" => ActiveModal::Advanced(settings),
                                "skins" => ActiveModal::SkinManager,
                                "categories" => ActiveModal::CategoryManager { selected_idx: 0, renaming: false, rename_buf: String::new() },
                                "columns" => ActiveModal::ColumnSort { selected_idx: 0, dragging_idx: None },
                                "recent" => ActiveModal::RecentSettings,
                                "shortcut" => APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().make_edit_shortcut_modal(0, 0, 0).unwrap()),
                                "search" => ActiveModal::Search(SearchDialogState::new("测试草稿".into())),
                                _ => unreachable!(),
                            };
                            show_centered_modal(modal);
                            APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd)
                        }
                    };
                    assert_ne!(hwnd, 0);
                    prepare_close_state(main, state);
                    let before = close_main_snapshot(main);
                    assert_ordinary_window(hwnd, name);
                    foreground_for_close_test(hwnd);
                    if state == "expanded" {
                        assert_paint_settles(hwnd, name);
                        capture_full(hwnd, &base.join(format!("dialog-close-shots/{name}-{command}.png")));
                    }
                    if command == 0 { SendMessageW(hwnd, WM_CLOSE, 0, 0); }
                    else { SendMessageW(hwnd, WM_COMMAND, command as usize, 0); }
                    assert_eq!(IsWindow(hwnd), 0, "{name}: 窗口必须关闭");
                    assert_ne!(GetForegroundWindow(), main, "{name}/{state}: 关闭不能激活主窗口");
                    assert_eq!(close_main_snapshot(main), before, "{name}/{state}: 主窗口状态保持");
                    advanced_window::tick(main);
                    assert_ne!(GetForegroundWindow(), main, "{name}: 关闭后采样不能抢焦点");
                    eprintln!("{name}/{state}/{command}: 关闭保持主窗口状态");
                }
            }
        }
        enable(true);
        // 已有独立窗口保持，子编辑器只恢复原父窗口和未提交草稿。
        prepare_close_state(main, "expanded");
        show_centered_modal(ActiveModal::About);
        let about = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        let editor = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().make_edit_shortcut_modal(0, 0, 0).unwrap());
        show_centered_modal(editor);
        let parent = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        native_dialogs::set_ctrl_text(parent, native_dialogs::ID_EDIT_TITLE, "保留未提交草稿");
        for name in ["system", "web", "rename"] {
            for command in [IDCANCEL, 0, IDOK] {
                // 系统选择必须实际选中一项；此处确认路径用名称编辑框检查。
                if command == IDOK && name != "rename" { continue; }
                queue(move |hwnd| {
                    foreground_for_close_test(hwnd);
                    assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(parent), 0);
                    if command == 0 { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
                    else { PostMessageW(hwnd, WM_COMMAND, command as usize, 0); }
                });
                match name {
                    "system" => { assert!(hotkey_dialog::choose_system(parent).is_none()); }
                    "web" => { assert!(web_link_dialog::show(parent, base.clone()).is_none()); }
                    "rename" => { assert_eq!(column_dialog::rename(parent, "子编辑器", "原名".into()), (command == IDOK).then(|| "原名".into())); }
                    _ => unreachable!(),
                }
                assert_ne!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(parent), 0);
                assert_eq!(GetForegroundWindow(), parent, "{name}: 返回原父编辑器");
                assert_eq!(native_dialogs::get_ctrl_text(parent, native_dialogs::ID_EDIT_TITLE), "保留未提交草稿");
                assert_ne!(IsWindow(about), 0);
            }
        }
        capture_full(parent, &base.join("dialog-close-shots/parent-restored.png"));
        SendMessageW(parent, WM_CLOSE, 0, 0);
        assert_ne!(IsWindow(about), 0);
        SendMessageW(about, WM_CLOSE, 0, 0);
        DestroyWindow(main);
    }
    enable(false);
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

/// 使用窗口状态而非屏幕截图验证隐藏、最小化、禁用和贴边裁剪没有被关闭操作改变。
unsafe fn close_main_snapshot(main: HWND) -> (i32, i32, i32, i32) {
    let region = CreateRectRgn(0, 0, 0, 0);
    let mut bounds: RECT = std::mem::zeroed();
    GetWindowRgn(main, region); GetRgnBox(region, &mut bounds); DeleteObject(region);
    (IsWindowVisible(main), IsIconic(main), windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(main), bounds.right - bounds.left)
}
unsafe fn prepare_close_state(main: HWND, state: &str) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    EnableWindow(main, 1);
    advanced_window::restore_docked(main);
    ShowWindow(main, SW_SHOWNOACTIVATE);
    let mut work: RECT = std::mem::zeroed();
    SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut _ as *mut _, 0);
    SetWindowPos(main, 0, work.left, work.top + 40, 350, 500, SWP_NOZORDER | SWP_NOACTIVATE);
    APP_STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().unwrap();
        let app = guard.as_mut().unwrap();
        for (key, value) in [(Setting::AutoHide, "1"), (Setting::HideDelay, "0"), (Setting::ShowDelay, "0"), (Setting::FocusOnHover, "1")] {
            app.user_cfg.advanced.set(key, value.into());
        }
    });
    match state {
        "hidden" => { ShowWindow(main, SW_HIDE); }
        "minimized" => { ShowWindow(main, SW_SHOWMINNOACTIVE); }
        "disabled" => { EnableWindow(main, 0); }
        "docked" => {
            for _ in 0..2 { advanced_window::tick_at(main, POINT { x: work.left + 20, y: work.top + 80 }); }
            for _ in 0..2 { advanced_window::tick_at(main, POINT { x: work.right - 10, y: work.bottom - 10 }); }
            let width = close_main_snapshot(main).3;
            assert!(width > 0 && width <= 3, "验收前必须贴边收起：{width}");
        }
        _ => {}
    }
}
unsafe fn foreground_for_close_test(hwnd: HWND) {
    let thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
    let foreground = GetWindowThreadProcessId(GetForegroundWindow(), ptr::null_mut());
    let attached = foreground != 0 && foreground != thread
        && windows_sys::Win32::System::Threading::AttachThreadInput(thread, foreground, 1) != 0;
    SetForegroundWindow(hwnd);
    if attached { windows_sys::Win32::System::Threading::AttachThreadInput(thread, foreground, 0); }
    assert_eq!(GetForegroundWindow(), hwnd, "关闭前必须在前台");
}

/// 系统文件/目录窗口不安装应用的测试定时器，从模态循环的线程定时器驱动关闭。
unsafe extern "system" fn step_system_dialog(_: HWND, _: u32, timer: usize, _: u32) {
    unsafe extern "system" fn find(hwnd: HWND, result: LPARAM) -> i32 {
        let mut class = [0u16; 32];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), 32);
        if IsWindowVisible(hwnd) != 0 && String::from_utf16_lossy(&class[..len.max(0) as usize]) == "#32770" {
            *(result as *mut HWND) = hwnd;
            return 0;
        }
        1
    }
    let mut hwnd = 0;
    EnumThreadWindows(windows_sys::Win32::System::Threading::GetCurrentThreadId(), Some(find), &mut hwnd as *mut HWND as LPARAM);
    if hwnd != 0 {
        KillTimer(0, timer);
        step(hwnd, TIMER);
    }
}


#[test]
fn spacing_preview_and_opacity_slider_when_requested() {
    let Some(base) = std::env::var_os("KSTART_SPACING_OPACITY_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let shots = base.join("spacing-opacity-shots");
    fs::create_dir_all(&shots).unwrap();
    let app = AppState::new(base, ActivePopupMenu::None).unwrap();
    let saved_spacing = app.user_cfg.advanced.spacing;
    APP_STATE.with_borrow_mut(|state| *state = Some(app));
    enable(true);
    unsafe {
        InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_BAR_CLASSES | ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES });
        let instance = GetModuleHandleW(ptr::null());
        let class = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc), hInstance: instance,
            lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        show_centered_modal(ActiveModal::Advanced(advanced::AdvancedSettings::default()));
        let parent = APP_STATE.with_borrow(|state| state.as_ref().unwrap().modal_hwnd);
        let preview_shots = shots.clone();
        queue(move |hwnd| {
            let combo = GetDlgItem(hwnd, 1003);
            let mut icon_pixels = [0; 5];
            for (mode, count) in icon_pixels.iter_mut().enumerate() {
                SendMessageW(combo, CB_SETCURSEL, mode, 0);
                SendMessageW(hwnd, WM_COMMAND, 1003 | ((CBN_SELCHANGE as usize) << 16), combo);
                let shot = preview_shots.join(format!("spacing-{mode}.png"));
                capture(hwnd, &shot);
                let image = image::open(shot).unwrap().to_rgb8();
                // 只统计第一行专用图标颜色，避免把文字或边框当成图标。
                *count = image.enumerate_pixels().filter(|(x, y, p)|
                    (202..390).contains(x) && (40..77).contains(y) && p.0 == [45, 126, 176]).count();
            }
            assert!(icon_pixels[0] > 30 && icon_pixels[1] == icon_pixels[0]);
            assert!(icon_pixels[2] > 2 * icon_pixels[0]);
            assert!(icon_pixels[3] == icon_pixels[2] && icon_pixels[4] == icon_pixels[2]);
            native_dialogs::set_ctrl_text(hwnd, 1004, "178");
            SendMessageW(combo, CB_SETCURSEL, 0, 0);
            SendMessageW(hwnd, WM_COMMAND, 1003 | ((CBN_SELCHANGE as usize) << 16), combo);
            assert_eq!(native_dialogs::get_ctrl_text(hwnd, 1004), "120");
            PostMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
        });
        let initial = [120; 5];
        APP_STATE.with_borrow_mut(|state| {
            let ActiveModal::Advanced(draft) = &mut state.as_mut().unwrap().modal else { unreachable!() };
            draft.spacing = initial;
        });
        advanced_dialog::select_page(parent, 3);
        SendMessageW(parent, WM_COMMAND, advanced_dialog::ID_SPACING as usize, 0);
        APP_STATE.with_borrow(|state| {
            let app = state.as_ref().unwrap();
            let ActiveModal::Advanced(draft) = &app.modal else { unreachable!() };
            assert_eq!(draft.spacing, [120, 120, 120, 120, 178]);
            assert_eq!(app.user_cfg.advanced.spacing, saved_spacing);
        });
        let widths = [90, 91, 120, 145, 170];
        APP_STATE.with_borrow_mut(|state| {
            let ActiveModal::Advanced(draft) = &mut state.as_mut().unwrap().modal else { unreachable!() };
            draft.spacing = widths;
        });
        let set_check = |key, checked: bool| {
            let index = advanced::FIELDS[3].iter().position(|field| field.key == key).unwrap();
            SendMessageW(GetDlgItem(parent, 2400 + index as i32), BM_SETCHECK, checked as usize, 0);
        };
        set_check(Setting::LargeIcons, true);
        for (right, hidden, expected_mode, close) in [
            (false, false, 2, IDOK), (true, false, 4, IDCANCEL), (true, true, 3, 0),
            (false, false, 2, IDCANCEL),
        ] {
            set_check(Setting::TitleRight, right);
            set_check(Setting::HideTitle, hidden);
            let (result, received) = std::sync::mpsc::channel();
            let linked_shots = shots.clone();
            let expected_width = if expected_mode == 2 && close != IDOK { 185 } else { widths[expected_mode] };
            queue(move |hwnd| {
                let selection = SendMessageW(GetDlgItem(hwnd, 1003), CB_GETCURSEL, 0, 0);
                let width = native_dialogs::get_ctrl_text(hwnd, 1004);
                let before = linked_shots.join(format!("linked-{expected_mode}-{close}.png"));
                capture(hwnd, &before);
                native_dialogs::set_ctrl_text(hwnd, 1004, "185");
                if close == IDOK {
                    let after = linked_shots.join("linked-width-185.png");
                    capture(hwnd, &after);
                    let icon_x = |path: &Path| image::open(path).unwrap().to_rgb8().enumerate_pixels()
                        .find(|(x, y, p)| (202..390).contains(x) && (40..77).contains(y)
                            && p.0 == [45, 126, 176]).map(|(x, _, _)| x);
                    result.send((selection, width, icon_x(&before).zip(icon_x(&after))
                        .is_some_and(|(start, end)| end > start))).unwrap();
                } else {
                    result.send((selection, width, true)).unwrap();
                }
                if close == 0 { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
                else { PostMessageW(hwnd, WM_COMMAND, close as usize, 0); }
            });
            SendMessageW(parent, WM_COMMAND, advanced_dialog::ID_SPACING as usize, 0);
            assert_eq!(received.try_recv().unwrap(),
                (expected_mode as isize, expected_width.to_string(), true),
                "必须读取尚未保存的外观选项，并带入匹配的宽度");
            assert_ne!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(parent), 0);
            APP_STATE.with_borrow(|state| {
                let ActiveModal::Advanced(draft) = &state.as_ref().unwrap().modal else { unreachable!() };
                assert_eq!(draft.spacing, [90, 91, 185, 145, 170]);
            });
        }
        for close in [IDCANCEL, 0, IDOK] {
            set_check(Setting::LargeIcons, true);
            set_check(Setting::HideTitle, false);
            set_check(Setting::TitleRight, true);
            let (result, received) = std::sync::mpsc::channel();
            let shot = shots.join(format!("bidirectional-{close}.png"));
            queue(move |hwnd| {
                let combo = GetDlgItem(hwnd, 1003);
                SendMessageW(combo, CB_SETCURSEL, 0, 0);
                SendMessageW(hwnd, WM_COMMAND, 1003 | ((CBN_SELCHANGE as usize) << 16), combo);
                let options = advanced_dialog::read(parent, advanced::AdvancedSettings::default(), &[]).unwrap().0;
                result.send(options.spacing_mode()).unwrap();
                capture_full(parent, &shot);
                if close == 0 { PostMessageW(hwnd, WM_CLOSE, 0, 0); }
                else { PostMessageW(hwnd, WM_COMMAND, close as usize, 0); }
            });
            SendMessageW(parent, WM_COMMAND, advanced_dialog::ID_SPACING as usize, 0);
            assert_eq!(received.try_recv().unwrap(), 0, "间距窗口切换样式时，外观表单应同步");
            let options = advanced_dialog::read(parent, advanced::AdvancedSettings::default(), &[]).unwrap().0;
            assert_eq!(options.spacing_mode(), if close == IDOK { 0 } else { 4 });
        }
        let index = advanced::FIELDS[3].iter().position(|field| field.key == Setting::ListOpacity).unwrap();
        let slider = GetDlgItem(parent, 2400 + index as i32);
        let mut class = [0u16; 64];
        let length = GetClassNameW(slider, class.as_mut_ptr(), 64);
        assert_eq!(String::from_utf16_lossy(&class[..length as usize]), "msctls_trackbar32");
        assert_eq!(SendMessageW(slider, advanced_dialog::TBM_GETPOS, 0, 0), 100);
        capture_full(parent, &shots.join("opacity-100.png"));
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{VK_HOME, VK_RIGHT, VK_LEFT, VK_NEXT, VK_END};
        for (key, value) in [(VK_HOME, 10), (VK_RIGHT, 11), (VK_NEXT, 21), (VK_LEFT, 20), (VK_END, 100)] {
            SendMessageW(slider, WM_KEYDOWN, key as usize, 0);
            SendMessageW(slider, WM_KEYUP, key as usize, 0);
            assert_eq!(SendMessageW(slider, advanced_dialog::TBM_GETPOS, 0, 0), value);
            let draft = advanced_dialog::read(parent, advanced::AdvancedSettings::default(), &[]).unwrap().0;
            assert_eq!(draft.number(Setting::ListOpacity), value as u32);
            if value == 20 {
                assert_eq!(native_dialogs::get_ctrl_text(parent, 2013), "20%");
                capture_full(parent, &shots.join("opacity-20.png"));
            }
        }
        let mut thumb: RECT = std::mem::zeroed();
        SendMessageW(slider, TBM_GETTHUMBRECT, 0, &mut thumb as *mut _ as LPARAM);
        let x = (thumb.left + thumb.right) / 2;
        let y = (thumb.top + thumb.bottom) / 2;
        let mouse = |x: i32| (x as u16 as usize | ((y as u16 as usize) << 16)) as LPARAM;
        SendMessageW(slider, WM_LBUTTONDOWN, 1, mouse(x));
        let mut previous = 100;
        for dx in [16, 40, 76] {
            SendMessageW(slider, WM_MOUSEMOVE, 1, mouse(x - dx));
            let value = SendMessageW(slider, advanced_dialog::TBM_GETPOS, 0, 0);
            assert!(value < previous, "拖动时滑块应连续下降");
            assert_eq!(native_dialogs::get_ctrl_text(parent, 2013), format!("{value}%"));
            previous = value;
        }
        SendMessageW(slider, WM_MOUSEMOVE, 1, mouse(x - 35));
        let final_value = SendMessageW(slider, advanced_dialog::TBM_GETPOS, 0, 0);
        assert!(final_value > previous, "拖动反向时数值应回升");
        SendMessageW(slider, WM_LBUTTONUP, 0, mouse(x - 35));
        assert_eq!(SendMessageW(slider, advanced_dialog::TBM_GETPOS, 0, 0), final_value);
        assert_paint_settles(parent, "列表透明度");
        capture_full(parent, &shots.join("opacity-after-drag.png"));
        APP_STATE.with_borrow(|state| assert_eq!(
            state.as_ref().unwrap().user_cfg.advanced.number(Setting::ListOpacity), 100));
        SendMessageW(parent, WM_CLOSE, 0, 0);
        APP_STATE.with_borrow_mut(|state| {
            let app = state.as_mut().unwrap();
            let view = &mut app.categories[0].groups[0].view;
            view.large_icons = Some(true);
            view.title_right = Some(true);
            view.spacing = Some(widths);
        });
        let (result, received) = std::sync::mpsc::channel();
        queue(move |hwnd| {
            result.send((SendMessageW(GetDlgItem(hwnd, 1003), CB_GETCURSEL, 0, 0),
                native_dialogs::get_ctrl_text(hwnd, 1004))).unwrap();
            let combo = GetDlgItem(hwnd, 1003);
            SendMessageW(combo, CB_SETCURSEL, 0, 0);
            SendMessageW(hwnd, WM_COMMAND, 1003 | ((CBN_SELCHANGE as usize) << 16), combo);
            native_dialogs::set_ctrl_text(hwnd, 1004, "176");
            PostMessageW(hwnd, WM_COMMAND, IDOK as usize, 0);
        });
        header_menu::run_column(0, 0, 0, header_menu::ColumnAction::Spacing);
        assert_eq!(received.try_recv().unwrap(), (4, "170".into()));
        APP_STATE.with_borrow(|state| {
            let app = state.as_ref().unwrap();
            let cat = &app.categories[0];
            assert_eq!(cat.groups[0].view.spacing, Some([176, 91, 120, 145, 170]));
            assert_eq!(cat.groups[0].view.settings(&app.user_cfg.advanced).spacing_mode(), 0);
            let cells = renderer::compute_visible_shortcut_rects(&app.skin_cfg, 500, 700, cat,
                &app.user_cfg.advanced, 0);
            assert_eq!(cells.first().map(|cell| cell.3), Some(176),
                "栏目里实际的快捷方式格宽应随当前小图标档位更新");
        });
        let mut defaults = advanced::AdvancedSettings::default();
        defaults.set(Setting::HideTitle, "1".into());
        for large in [false, true] {
            defaults.set(Setting::LargeIcons, u8::from(large).to_string());
            let (result, received) = std::sync::mpsc::channel();
            let shot = shots.join(format!("default-width-large-{large}.png"));
            queue(move |hwnd| {
                capture_full(hwnd, &shot);
                result.send(native_dialogs::get_ctrl_text(hwnd, 1004)).unwrap();
                PostMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
            });
            assert!(advanced_prompt::spacing(0, defaults.spacing, defaults.spacing_mode(), None).is_none());
            assert_eq!(received.try_recv().unwrap(), "80", "默认格宽在隐藏标题时保持一致");
        }
    }
    enable(false);
    APP_STATE.with_borrow_mut(|state| *state = None);
}

#[test]
fn blank_double_click_custom_add_when_requested() {
    let Some(base) = std::env::var_os("KSTART_BLANK_ADD_UI_BASE") else { return; };
    let base = PathBuf::from(base);
    let mut config = UserConfig::default();
    config.configured_skin = Some("LiveMessenger(搜索版)".into());
    config.window_width = 446; config.window_height = 680;
    config.save(&base);
    let mut app = AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
    app.append_column(0, "双击目标栏目".into()).unwrap();
    app.categories[0].active_group_index = 1;
    let mut pixpin = app.categories[0].groups[0].items[0].clone();
    pixpin.name = "PixPin".into();
    app.categories[0].groups[1].items.push(pixpin);
    let (_, ix, iy, _, _) = compute_visible_shortcut_rects(&app.skin_cfg, 446, 680,
        &app.categories[0], &app.user_cfg.advanced, 0)[0];
    let blank = (ix + 110, iy + 5);
    assert_eq!(renderer::hit_test_main_for_drag(blank.0, blank.1, 446, 680, &app.skin_cfg,
        &app.skin_assets, &app.categories, 0, &app.user_cfg.advanced, 0), HitTarget::ShortcutItem(0));
    assert_eq!(hit_test_main(blank.0, blank.1, 446, 680, &app.skin_cfg,
        &app.skin_assets, &app.categories, 0, &app.user_cfg.advanced, 0), HitTarget::ListBlank);
    let point = blank;
    let before = fs::read(base.join("user/data.json")).unwrap();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(native_modal_wnd_proc), hInstance: instance,
            lpszClassName: native.as_ptr(), ..std::mem::zeroed() });
        let class = to_wide("KStartBlankAddRegression");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(main_wnd_proc), hInstance: instance,
            style: CS_DBLCLKS, lpszClassName: class.as_ptr(), ..std::mem::zeroed() });
        let main = CreateWindowExW(0, class.as_ptr(), ptr::null(), WS_POPUP,
            100, 100, 446, 680, 0, 0, instance, ptr::null());
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);
        ShowWindow(main, SW_SHOWNOACTIVATE);
        let pos = (point.0 as usize | ((point.1 as usize) << 16)) as LPARAM;
        SendMessageW(main, WM_MOUSEMOVE, 0, pos);
        APP_STATE.with(|cell| {
            let guard = cell.try_borrow().unwrap(); let app = guard.as_ref().unwrap();
            assert_eq!(app.hover_target, HitTarget::ListBlank);
            assert!(tooltip::hover_content(app).is_none(), "名称右侧空白不能显示快捷方式提示");
        });
        apply_cursor_for_hit(HitTarget::ListBlank);
        assert_eq!(windows_sys::Win32::UI::WindowsAndMessaging::GetCursor(), LoadCursorW(0, IDC_ARROW));
        capture(main, &base.join("pixpin-right-blank.png"));
        for close in [IDCANCEL as usize, 0, IDOK as usize] {
            SendMessageW(main, WM_LBUTTONDOWN, 1, pos);
            SendMessageW(main, WM_LBUTTONUP, 0, pos);
            APP_STATE.with(|cell| assert!(!matches!(cell.try_borrow().unwrap().as_ref().unwrap().modal,
                ActiveModal::EditShortcut(_)), "空白处单击不能打开编辑器"));
            SendMessageW(main, WM_LBUTTONDBLCLK, 1, pos);
            SendMessageW(main, WM_LBUTTONUP, 0, pos);
            let editor = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap(); let app = guard.as_ref().unwrap();
                let ActiveModal::EditShortcut(draft) = &app.modal else { panic!("空白处双击应打开自定义添加"); };
                assert!(draft.is_new);
                assert_eq!((draft.cat_idx, draft.grp_idx), (0,1));
                app.modal_hwnd
            });
            assert_ne!(editor, 0);
            assert_paint_settles(editor, "空白处双击自定义添加");
            capture(editor, &base.join("blank-double-click.png"));
            if close == IDOK as usize {
                native_dialogs::set_ctrl_text(editor, native_dialogs::ID_EDIT_TITLE, "双击新建验证");
                native_dialogs::set_ctrl_text(editor, native_dialogs::ID_EDIT_PATH, "notepad.exe");
            }
            if close == 0 { SendMessageW(editor, WM_CLOSE, 0, 0); }
            else { SendMessageW(editor, WM_COMMAND, close, 0); }
            assert_eq!(IsWindow(editor), 0);
            if close == IDOK as usize {
                APP_STATE.with(|cell| {
                    let guard = cell.try_borrow().unwrap(); let app = guard.as_ref().unwrap();
                    assert!(app.categories[0].groups[1].items.iter().any(|item| item.name == "双击新建验证"));
                });
                assert_ne!(fs::read(base.join("user/data.json")).unwrap(), before);
            } else { assert_eq!(fs::read(base.join("user/data.json")).unwrap(), before); }
        }
        DestroyWindow(main);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
}

#[test]
fn main_startup_and_close_do_not_steal_focus() {
    let temp = std::env::temp_dir().join(format!(
        "kstart_focus_regression_{}_{}",
        std::process::id(),
        crate::local_clock::now().timestamp_micros()
    ));
    let _ = fs::remove_dir_all(&temp);
    fs::create_dir_all(temp.join("user")).unwrap();
    fn copy_dir(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap().flatten() {
            let ty = entry.file_type().unwrap();
            let target = dst.join(entry.file_name());
            if ty.is_dir() { copy_dir(&entry.path(), &target); }
            else { fs::copy(entry.path(), target).unwrap(); }
        }
    }
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    copy_dir(&repo_root.join("assets"), &temp.join("assets"));
    copy_dir(&repo_root.join("skin").join("LiveMessenger(搜索版)"), &temp.join("skin").join("LiveMessenger(搜索版)"));
    let mut app = AppState::new(temp.clone(), ActivePopupMenu::None).unwrap();
    app.user_cfg.enable_list = true;
    app.user_cfg.advanced.set(Setting::CloseMinimizes, "1".into());
    let (w, h) = (app.user_cfg.window_width, app.user_cfg.window_height);
    let find_target = |expected: HitTarget| -> Option<(i32, i32)> {
        for y in 0..h.min(80) {
            for x in 0..w {
                if hit_test_main(
                    x,
                    y,
                    w,
                    h,
                    &app.skin_cfg,
                    &app.skin_assets,
                    &app.categories,
                    app.active_category,
                    &app.user_cfg.advanced,
                    0,
                ) == expected
                {
                    return Some((x, y));
                }
            }
        }
        None
    };
    let min_pt = find_target(HitTarget::TitleMin);
    let close_pt = find_target(HitTarget::TitleClose);
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let class = to_wide("KStartMainFocusRegression");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(main_wnd_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        });
        let background = CreateWindowExW(
            0,
            to_wide("STATIC").as_ptr(),
            to_wide("背景前台窗口").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            320,
            220,
            0,
            0,
            instance,
            ptr::null(),
        );
        assert_ne!(background, 0);
        ShowWindow(background, SW_SHOWNORMAL);
        let current_thread = windows_sys::Win32::System::Threading::GetCurrentThreadId();
        let foreground_thread = GetWindowThreadProcessId(GetForegroundWindow(), ptr::null_mut());
        let attached = foreground_thread != 0
            && foreground_thread != current_thread
            && windows_sys::Win32::System::Threading::AttachThreadInput(
                current_thread,
                foreground_thread,
                1,
            ) != 0;
        SetForegroundWindow(background);
        if attached {
            windows_sys::Win32::System::Threading::AttachThreadInput(
                current_thread,
                foreground_thread,
                0,
            );
        }
        assert_eq!(GetForegroundWindow(), background, "测试前背景窗口应位于前台");

        let main = CreateWindowExW(
            main_window_ex_style(false),
            class.as_ptr(),
            ptr::null(),
            WS_POPUP
                | WS_THICKFRAME
                | WS_SYSMENU
                | WS_MINIMIZEBOX
                | windows_sys::Win32::UI::WindowsAndMessaging::WS_CLIPCHILDREN,
            420,
            80,
            w,
            h,
            0,
            0,
            instance,
            ptr::null(),
        );
        assert_ne!(main, 0);
        APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = main);

        // 1. 启动同步显示：应可见且不抢占前台焦点。
        advanced_window::sync_list_visibility(main);
        assert_ne!(IsWindowVisible(main), 0);
        assert_ne!(GetForegroundWindow(), main, "启动显示主界面不应抢占焦点");

        // 2. 最小化与隐藏：均不应抢占前台焦点。
        for tray_mode in ["1", "0"] {
            APP_STATE.with(|cell| {
                cell.try_borrow_mut()
                    .unwrap()
                    .as_mut()
                    .unwrap()
                    .user_cfg
                    .advanced
                    .set(Setting::TrayVisibility, tray_mode.into());
            });
            ShowWindow(main, SW_SHOWNOACTIVATE);
            advanced_window::minimize_main(main);
            assert_ne!(GetForegroundWindow(), main, "最小化/隐藏不应抢占焦点");
        }

        // 3. 点击最小化按钮与关闭按钮（关闭最小化模式）：按下和松开均不应把焦点切给主窗口。
        for pt in [min_pt, close_pt].into_iter().flatten() {
            APP_STATE.with(|cell| {
                cell.try_borrow_mut()
                    .unwrap()
                    .as_mut()
                    .unwrap()
                    .user_cfg
                    .advanced
                    .set(Setting::TrayVisibility, "1".into());
            });
            ShowWindow(main, SW_SHOWNOACTIVATE);
            let lparam = (pt.0 as usize | ((pt.1 as usize) << 16)) as LPARAM;
            SendMessageW(main, WM_LBUTTONDOWN, 1, lparam);
            assert_ne!(GetForegroundWindow(), main, "按下关闭/最小化按钮不应抢占焦点");
            SendMessageW(main, WM_LBUTTONUP, 0, lparam);
            assert_ne!(GetForegroundWindow(), main, "松开关闭/最小化按钮不应抢占焦点");
            assert_ne!(IsIconic(main), 0, "点击关闭/最小化按钮后主窗口应最小化");
        }

        // 4. 模拟通过主窗口入口触发系统安全警告等原生弹窗，关闭后不应激活或显示主窗口。
        ShowWindow(main, SW_HIDE);
        dialog_lifecycle::with_modal_owner(main, |safe_owner| {
            assert_eq!(safe_owner, 0, "主窗口启动外部目标时不应把主窗口作为系统弹窗 owner");
            let warning = CreateWindowExW(
                0,
                to_wide("STATIC").as_ptr(),
                to_wide("打开文件 - 安全警告").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                160,
                160,
                320,
                180,
                safe_owner,
                0,
                instance,
                ptr::null(),
            );
            assert_ne!(warning, 0);
            ShowWindow(warning, SW_SHOWNORMAL);
            SetForegroundWindow(warning);
            DestroyWindow(warning);
        });
        assert_eq!(IsWindowVisible(main), 0, "系统弹窗关闭后隐藏的主窗口不能显示");
        assert_ne!(GetForegroundWindow(), main, "系统弹窗关闭后主窗口不能获取焦点");

        DestroyWindow(main);
        DestroyWindow(background);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
    let _ = fs::remove_dir_all(&temp);
}

#[test]
fn edit_shortcut_remark_scrollbar_is_shown_only_when_needed() {
    let temp = std::env::temp_dir().join(format!(
        "kstart_remark_scroll_{}_{}",
        std::process::id(),
        crate::local_clock::now().timestamp_micros()
    ));
    let _ = fs::remove_dir_all(&temp);
    fs::create_dir_all(temp.join("user")).unwrap();
    fn copy_dir(src: &Path, dst: &Path) {
        fs::create_dir_all(dst).unwrap();
        for entry in fs::read_dir(src).unwrap().flatten() {
            let ty = entry.file_type().unwrap();
            let target = dst.join(entry.file_name());
            if ty.is_dir() { copy_dir(&entry.path(), &target); }
            else { fs::copy(entry.path(), target).unwrap(); }
        }
    }
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    copy_dir(&repo_root.join("assets"), &temp.join("assets"));
    copy_dir(&repo_root.join("skin").join("LiveMessenger(搜索版)"), &temp.join("skin").join("LiveMessenger(搜索版)"));
    let app = AppState::new(temp.clone(), ActivePopupMenu::None).unwrap();
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let native = to_wide(NATIVE_MODAL_CLASS_NAME);
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(native_modal_wnd_proc),
            hInstance: instance,
            lpszClassName: native.as_ptr(),
            ..std::mem::zeroed()
        });
        let draft = EditShortcutDialogState {
            is_new: false,
            recent_button: false,
            shortcut_id: "test".into(),
            cat_idx: 0,
            grp_idx: 0,
            item_idx: 0,
            title: "测试快捷方式".into(),
            target_path: "notepad.exe".into(),
            target_kind_hint: None,
            args: String::new(),
            work_dir: String::new(),
            icon_key: String::new(),
            pending_icon_16: None,
            text_color: RgbColor { r: 0, g: 0, b: 0 },
            use_default_color: true,
            hotkey: String::new(),
            minimize_on_run: false,
            remark: "111".into(),
            active_tab: 1,
            active_field: EditShortcutField::Remark,
        };
        show_centered_modal(ActiveModal::EditShortcut(draft));
        let dlg = APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
        assert_ne!(dlg, 0);
        let remark = GetDlgItem(dlg, native_dialogs::ID_EDIT_REMARK);
        assert_ne!(remark, 0);
        assert_eq!(
            GetPropW(remark, to_wide(dialog_scrollbars::SOURCE).as_ptr()),
            0,
            "备注框应由 EDIT 自身管理滚动条，不能挂载独立窄条"
        );
        assert_eq!(
            GetWindowLongW(remark, GWL_STYLE) as u32 & WS_VSCROLL,
            0,
            "短备注不应显示垂直滚动条"
        );
        assert_paint_settles(dlg, "短备注页签");
        if let Some(path) = std::env::var_os("KSTART_REMARK_SHOT") {
            capture_full(dlg, &PathBuf::from(path));
        }

        let long_text = (1..=40).map(|i| format!("第 {i} 行备注内容")).collect::<Vec<_>>().join("\r\n");
        native_dialogs::set_ctrl_text(dlg, native_dialogs::ID_EDIT_REMARK, &long_text);
        assert_ne!(
            GetWindowLongW(remark, GWL_STYLE) as u32 & WS_VSCROLL,
            0,
            "长备注超出高度后应显示原生垂直滚动条"
        );

        native_dialogs::set_ctrl_text(dlg, native_dialogs::ID_EDIT_REMARK, "111");
        assert_eq!(
            GetWindowLongW(remark, GWL_STYLE) as u32 & WS_VSCROLL,
            0,
            "改回短备注后应隐藏垂直滚动条"
        );

        SendMessageW(dlg, WM_CLOSE, 0, 0);
        assert_eq!(IsWindow(dlg), 0);
    }
    APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
    let _ = fs::remove_dir_all(&temp);
}
