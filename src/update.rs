//! 手动升级：后台准备更新，主线程展示状态，退出后由独立进程替换文件。
use crate::{
    native_dialogs::{create_ctrl, set_ctrl_text},
    to_wide,
};
#[cfg(test)]
use kstart::updater::parse_metadata;
use kstart::updater::{version, PreparedUpdate, Release, Status};
use std::sync::mpsc;
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{GetStockObject, COLOR_BTNFACE},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
};
pub const CHECK: i32 = 1710;
const START: i32 = 1711;
pub(crate) const TEXT: i32 = 1712;
// 只读 EDIT 不会自动隐藏无须滚动的竖条；内容和尺寸变化时统一更新。
unsafe extern "system" fn text_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM,
    id: usize, _: usize) -> LRESULT {
    use windows_sys::Win32::{Graphics::Gdi::*, UI::Shell::*};
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(text_proc), id);
        return DefSubclassProc(hwnd, msg, wp, lp);
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if matches!(msg, WM_SETTEXT | WM_SIZE | WM_SETFONT) {
        let mut rect: RECT = std::mem::zeroed();
        SendMessageW(hwnd, windows_sys::Win32::UI::Controls::EM_GETRECT, 0,
            &mut rect as *mut _ as LPARAM);
        let dc = GetDC(hwnd);
        let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
        let old = SelectObject(dc, font);
        let mut metrics: TEXTMETRICW = std::mem::zeroed();
        let measured = GetTextMetricsW(dc, &mut metrics) != 0;
        SelectObject(dc, old);
        ReleaseDC(hwnd, dc);
        if measured {
            let lines = SendMessageW(hwnd, windows_sys::Win32::UI::Controls::EM_GETLINECOUNT, 0, 0);
            let needed = lines * metrics.tmHeight as isize > (rect.bottom - rect.top) as isize;
            let visible = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VSCROLL != 0;
            if needed != visible { windows_sys::Win32::UI::Controls::ShowScrollBar(hwnd, SB_VERT, needed as i32); }
        }
    }
    result
}
const VIEW_RELEASE: i32 = 1713;
const RELEASES_URL: &str = "https://github.com/makaixcom/KStart/releases";
const PROGRESS: i32 = 1714;
enum Event {
    Checked(Result<Release, String>),
    Prepared(Result<PreparedUpdate, String>),
    Progress(Status),
}
struct State {
    rx: mpsc::Receiver<Event>,
    tx: mpsc::Sender<Event>,
    release: Option<Release>,
    busy: bool,
    background: bool,
    quiet: bool,
}
pub unsafe fn show(owner: HWND) {
    show_window(owner, true);
}
/// 启动检查只执行一次；关闭自动检查时，安静升级选项不主动发起联网。
pub unsafe fn startup(owner: HWND) {
    let options = crate::APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let settings = &guard.as_ref()?.user_cfg.advanced;
        settings
            .enabled(crate::Setting::CheckUpdates)
            .then_some(settings.enabled(crate::Setting::AutoInstallUpdates))
    });
    if let Some(quiet) = options {
        create_window(owner, true, true, quiet);
    }
}
unsafe fn show_window(owner: HWND, check_network: bool) {
    create_window(owner, check_network, false, false);
}
pub(super) unsafe fn create_window(owner: HWND, check_network: bool, background: bool, quiet: bool) {
    use windows_sys::Win32::UI::Controls::{
        InitCommonControlsEx, ICC_PROGRESS_CLASS, INITCOMMONCONTROLSEX,
    };
    InitCommonControlsEx(&INITCOMMONCONTROLSEX {
        dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_PROGRESS_CLASS,
    });
    let class = to_wide("KStartUpdateDialogClass");
    let instance = GetModuleHandleW(std::ptr::null());
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        hCursor: LoadCursorW(0, IDC_ARROW),
        hbrBackground: (COLOR_BTNFACE + 1) as _,
        ..std::mem::zeroed()
    };
    RegisterClassW(&wc);
    let existing = FindWindowW(class.as_ptr(), std::ptr::null());
    if existing != 0 {
        if !background {
            let state = GetWindowLongPtrW(existing, GWLP_USERDATA) as *mut State;
            if !state.is_null() {
                (*state).background = false;
                (*state).quiet = false;
            }
            ShowWindow(existing, SW_SHOW);
            SetForegroundWindow(existing);
        }
        return;
    }
    let mut rect = std::mem::zeroed();
    GetWindowRect(owner, &mut rect);
    let hwnd = CreateWindowExW(
        0,
        class.as_ptr(),
        to_wide("检查升级").as_ptr(),
        WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | WS_CLIPCHILDREN,
        rect.left + (rect.right - rect.left - 540) / 2,
        rect.top + 30,
        540,
        390,
        // 独立窗口不继承入口窗口的置顶层级。
        0,
        0,
        instance,
        std::ptr::null(),
    );
    if hwnd == 0 {
        return;
    }
    let font = GetStockObject(17);
    let text = create_ctrl(
        hwnd,
        font,
        "EDIT",
        "正在连接 GitHub，检查最新正式版本…",
        WS_EX_CLIENTEDGE,
        WS_TABSTOP | WS_VSCROLL | ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32 | ES_READONLY as u32,
        12,
        12,
        500,
        250,
        TEXT,
    );
    windows_sys::Win32::UI::Shell::SetWindowSubclass(text, Some(text_proc), 0x4b5355, 0);
    set_ctrl_text(hwnd, TEXT, "正在连接 GitHub，检查最新正式版本…");
    let progress = create_ctrl(
        hwnd,
        font,
        "msctls_progress32",
        "",
        0,
        0,
        12,
        274,
        488,
        10,
        PROGRESS,
    );
    ShowWindow(progress, SW_HIDE);
    SendMessageW(
        GetDlgItem(hwnd, TEXT),
        windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT,
        4 * 1024 * 1024,
        0,
    );
    create_ctrl(
        hwnd,
        font,
        "BUTTON",
        "查看 Release 页面",
        0,
        WS_TABSTOP,
        12,
        292,
        160,
        28,
        VIEW_RELEASE,
    );
    create_ctrl(
        hwnd,
        font,
        "BUTTON",
        "开始升级",
        0,
        WS_TABSTOP,
        290,
        292,
        110,
        28,
        START,
    );
    create_ctrl(
        hwnd, font, "BUTTON", "关闭", 0, WS_TABSTOP, 412, 292, 88, 28, IDCANCEL,
    );
    EnableWindow(GetDlgItem(hwnd, START), 0);
    let (tx, rx) = mpsc::channel();
    let worker = tx.clone();
    SetWindowLongPtrW(
        hwnd,
        GWLP_USERDATA,
        Box::into_raw(Box::new(State {
            tx,
            rx,
            release: None,
            busy: false,
            background,
            quiet,
        })) as isize,
    );
    crate::dialog_layout::install(hwnd, false);
    SetTimer(hwnd, 1, 150, None);
    if !background {
        ShowWindow(hwnd, SW_SHOW);
    }
    if check_network {
        std::thread::spawn(move || {
            let result = kstart::updater::check();
            let _ = worker.send(Event::Checked(result));
        });
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
    if !p.is_null() {
        if msg == WM_NCDESTROY {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(p));
        } else if msg == WM_CLOSE || (msg == WM_COMMAND && wp as u16 as i32 == IDCANCEL) {
            if !(*p).busy {
                crate::dialog_lifecycle::destroy(hwnd);
            }
            return 0;
        } else if msg == WM_COMMAND && wp as u16 as i32 == VIEW_RELEASE {
            // 浏览发布页无需检查结果，检查中、失败或已是最新版时也可打开。
            crate::launch_target_url_or_path(RELEASES_URL, "", "", hwnd);
            return 0;
        } else if msg == WM_COMMAND && wp as u16 as i32 == START {
            if !(*p).busy {
                if let Some(release) = (*p).release.clone() {
                    if version(&release.version) <= version(env!("CARGO_PKG_VERSION")) {
                        return 0;
                    }
                    let locked = crate::APP_STATE
                        .with(|c| {
                            c.try_borrow().ok().and_then(|g| {
                                g.as_ref().map(|a| {
                                    a.user_cfg.startup_lock
                                        && a.user_cfg
                                            .advanced
                                            .enabled(crate::Setting::BlockLockedExit)
                                })
                            })
                        })
                        .unwrap_or(true);
                    if locked {
                        if (*p).background {
                            crate::dialog_lifecycle::destroy(hwnd);
                        } else {
                            set_ctrl_text(hwnd, TEXT, "请先解除主窗口锁定，再开始升级。");
                        }
                        return 0;
                    }
                    (*p).busy = true;
                    EnableWindow(GetDlgItem(hwnd, START), 0);
                    EnableWindow(GetDlgItem(hwnd, IDCANCEL), 0);
                    ShowWindow(GetDlgItem(hwnd, PROGRESS), SW_SHOW);
                    set_ctrl_text(hwnd,TEXT,"正在下载、校验并解压更新，请稍候。完成后将自动退出并重启。\r\n用户配置和快捷方式会保留。");
                    let tx = (*p).tx.clone();
                    let quiet = (*p).quiet;
                    std::thread::spawn(move || {
                        let progress = tx.clone();
                        let result = kstart::updater::launch(&release, quiet, move |status| {
                            let _ = progress.send(Event::Progress(status));
                        });
                        let _ = tx.send(Event::Prepared(result));
                    });
                }
            }
            return 0;
        } else if msg == WM_TIMER {
            while let Ok(event) = (*p).rx.try_recv() {
                let mut start_quietly = false;
                if (*p).background {
                    if let Event::Checked(result) = &event {
                        let newer = result.as_ref().ok().is_some_and(|r| {
                            version(&r.version) > version(env!("CARGO_PKG_VERSION"))
                        });
                        // 自动检查在没有新版本或联网失败时保持安静，并释放隐藏窗口。
                        if !newer {
                            crate::dialog_lifecycle::destroy(hwnd);
                            return 0;
                        }
                        if (*p).quiet {
                            start_quietly = true;
                        } else {
                            (*p).background = false;
                            ShowWindow(hwnd, SW_SHOW);
                        }
                    }
                }
                let exits = matches!(&event, Event::Prepared(Ok(_)));
                let result: Result<(), String> = match event {
                    Event::Progress(status) => {
                        let percent = match status.phase {
                            kstart::updater::Phase::Downloading => status
                                .total
                                .filter(|&n| n > 0)
                                .map(|n| status.downloaded.saturating_mul(80) / n)
                                .unwrap_or(0)
                                .min(80),
                            kstart::updater::Phase::Verifying => 85,
                            kstart::updater::Phase::Extracting => 90,
                            _ => 100,
                        };
                        SendMessageW(
                            GetDlgItem(hwnd, PROGRESS),
                            windows_sys::Win32::UI::Controls::PBM_SETPOS,
                            percent as usize,
                            0,
                        );
                        set_ctrl_text(hwnd,TEXT,&format!("{}\r\n\r\n用户配置和快捷方式会保留。更新准备完成后，KStart 将退出并自动重启。",status.message));
                        Ok(())
                    }
                    Event::Checked(result) => result.and_then(|release| {
                        (*p).release = None;
                        EnableWindow(GetDlgItem(hwnd, START), 0);
                        let latest = version(&release.version)
                            .ok_or("服务器版本号无效（应为 主.次.修订）")?;
                        let current = version(env!("CARGO_PKG_VERSION")).ok_or("当前版本号无效")?;
                        let status = if latest > current {
                            "发现新版本，可开始升级。"
                        } else {
                            "当前已是最新版本，无需升级。"
                        };
                        set_ctrl_text(
                            hwnd,
                            TEXT,
                            &format!(
                                "当前版本：{}\r\n最新版本：{}\r\n{}\r\n\r\n升级描述：\r\n{}",
                                env!("CARGO_PKG_VERSION"),
                                release.version,
                                status,
                                release.notes.replace("\r\n", "\n").replace('\n', "\r\n")
                            ),
                        );
                        (*p).release = Some(release);
                        EnableWindow(GetDlgItem(hwnd, START), i32::from(latest > current));
                        Ok(())
                    }),
                    Event::Prepared(result) => result.and_then(|update| {
                        let (main, locked) = crate::APP_STATE
                            .with(|c| {
                                c.try_borrow().ok().and_then(|g| {
                                    g.as_ref().map(|a| {
                                        (
                                            a.main_hwnd,
                                            a.user_cfg.startup_lock
                                                && a.user_cfg
                                                    .advanced
                                                    .enabled(crate::Setting::BlockLockedExit),
                                        )
                                    })
                                })
                            })
                            .ok_or("主窗口不可用")?;
                        if locked {
                            return Err("请先解除主窗口锁定，再开始升级。".into());
                        }
                        update.commit()?;
                        // 退出流程可能同步销毁本窗口，返回后不得再次访问窗口状态。
                        crate::request_main_close(main, true);
                        Ok(())
                    }),
                };
                if let Err(error) = result {
                    if (*p).background {
                        crate::dialog_lifecycle::destroy(hwnd);
                        return 0;
                    }
                    (*p).busy = false;
                    EnableWindow(GetDlgItem(hwnd, IDCANCEL), 1);
                    (*p).release = None;
                    EnableWindow(GetDlgItem(hwnd, START), 0);
                    set_ctrl_text(hwnd,TEXT,&format!("升级未完成：\r\n{error}\r\n\r\n请关闭后重新检查，或到 GitHub Release 手动下载。"));
                } else if exits {
                    return 0;
                }
                if start_quietly {
                    PostMessageW(hwnd, WM_COMMAND, START as usize, 0);
                }
            }
            return 0;
        }
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_check_visibility_when_requested() {
        if std::env::var_os("KSTART_UPDATE_UI").is_none() {
            return;
        }
        unsafe {
            for (quiet, release, expected_visible) in [
                (false, Ok(metadata("9.0.0")), true),
                (true, Ok(metadata("9.0.0")), false),
                (false, Ok(metadata(env!("CARGO_PKG_VERSION"))), false),
                (false, Err("测试断网".into()), false),
            ] {
                create_window(0, false, true, quiet);
                let hwnd = FindWindowW(
                    to_wide("KStartUpdateDialogClass").as_ptr(),
                    std::ptr::null(),
                );
                assert_ne!(hwnd, 0);
                assert_eq!(IsWindowVisible(hwnd), 0);
                let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
                (*p).tx.send(Event::Checked(release)).unwrap();
                SendMessageW(hwnd, WM_TIMER, 1, 0);
                if expected_visible {
                    assert_ne!(IsWindowVisible(hwnd), 0);
                    crate::dialog_lifecycle::destroy(hwnd);
                } else if quiet {
                    assert_ne!(IsWindow(hwnd), 0);
                    assert_eq!(IsWindowVisible(hwnd), 0);
                    let mut command: MSG = std::mem::zeroed();
                    assert_ne!(
                        PeekMessageW(&mut command, hwnd, WM_COMMAND, WM_COMMAND, PM_REMOVE),
                        0
                    );
                    assert_eq!(command.wParam, START as usize);
                    (*p).tx
                        .send(Event::Prepared(Err("测试下载失败".into())))
                        .unwrap();
                    SendMessageW(hwnd, WM_TIMER, 1, 0);
                    assert_eq!(IsWindow(hwnd), 0);
                } else {
                    assert_eq!(IsWindow(hwnd), 0);
                }
            }
        }
    }
    fn metadata(v: &str) -> Release {
        parse_metadata(&serde_json::json!({
            "version":v, "notes":"新增中文搜索\n修复 \"引号\" 和路径 C:\\工具\\KStart\n完整说明",
            "sha256":"a".repeat(64),
            "download_url":format!("https://github.com/makaixcom/KStart/releases/download/{v}/KStart-{v}-windows-x64.zip"),
            "release_url":format!("https://github.com/makaixcom/KStart/releases/tag/{v}")
        }).to_string()).unwrap()
    }
    #[test]
    fn metadata_validation() {
        let original = metadata("9.0.0");
        assert!(original.notes.contains("\n修复 \"引号\" 和路径 C:\\工具"));
        assert!(parse_metadata("{invalid")
            .unwrap_err()
            .contains("格式或字段错误"));
        let base = serde_json::json!({"version":original.version,"notes":original.notes,
            "sha256":original.sha256,"download_url":original.download_url,"release_url":original.release_url});
        for field in ["version", "notes", "sha256", "download_url", "release_url"] {
            let mut value = base.clone();
            value.as_object_mut().unwrap().remove(field);
            assert!(parse_metadata(&value.to_string()).is_err(), "缺少 {field}");
            for invalid in [
                serde_json::Value::Null,
                serde_json::json!(123),
                serde_json::json!(""),
            ] {
                value = base.clone();
                value[field] = invalid;
                assert!(parse_metadata(&value.to_string()).is_err(), "无效 {field}");
            }
        }
        for (field, bad) in [
            ("sha256", "z".repeat(64)),
            ("notes", " \r\n".into()),
            ("download_url", "https://example.com/evil.zip".into()),
            (
                "release_url",
                "https://github.com/makaixcom/KStart/releases/tag/8.0.0".into(),
            ),
        ] {
            let mut value = base.clone();
            value[field] = serde_json::json!(bad);
            assert!(parse_metadata(&value.to_string()).is_err());
        }
        assert_eq!(version(&metadata("v9.0.0").version), version("9.0.0"));
    }
    #[test]
    fn generated_metadata_when_requested() {
        let Some(path) = std::env::var_os("KSTART_VERSION_FIXTURE") else {
            return;
        };
        let release = parse_metadata(&std::fs::read_to_string(path).unwrap()).unwrap();
        assert_eq!(release.version, "9.0.0");
        assert!(release
            .notes
            .contains("修复 \"引号\" 和路径 C:\\工具\\KStart"));
        assert!(release.notes.chars().count() > 32767);
    }
    #[test]
    fn native_update_dialog_when_requested() {
        if std::env::var_os("KSTART_UPDATE_UI").is_none() {
            return;
        }
        unsafe {
            show_window(0, false);
            let hwnd = FindWindowW(
                to_wide("KStartUpdateDialogClass").as_ptr(),
                std::ptr::null(),
            );
            assert_ne!(hwnd, 0);
            assert_eq!(GetWindowLongW(GetDlgItem(hwnd, TEXT), GWL_STYLE) as u32 & WS_VSCROLL, 0,
                "短检查状态不显示滚动条");
            assert_ne!(windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(GetDlgItem(hwnd, VIEW_RELEASE)), 0,
                "检查尚未完成时也应可查看固定发布页");
            assert_ne!(GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_CAPTION, 0);
            let p = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
            (*p).tx
                .send(Event::Checked(Ok({
                    let mut r = metadata("9.0.0");
                    r.notes = "中文升级描述\n".repeat(6000);
                    r
                })))
                .unwrap();
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            let displayed = crate::native_dialogs::get_ctrl_text(hwnd, TEXT);
            assert!(displayed.contains("9.0.0"));
            assert_eq!(displayed.matches("中文升级描述").count(), 6000);
            use windows_sys::Win32::UI::{Controls::*, Input::KeyboardAndMouse::IsWindowEnabled};
            assert_ne!(IsWindowEnabled(GetDlgItem(hwnd, START)), 0);
            assert_ne!(IsWindowEnabled(GetDlgItem(hwnd, VIEW_RELEASE)), 0);
            let edit = GetDlgItem(hwnd, TEXT);
            assert_ne!(GetWindowLongW(edit, GWL_STYLE) as u32 & WS_VSCROLL, 0,
                "长更新说明显示系统滚动条");
            let mut client: RECT = std::mem::zeroed();
            let mut bounds: RECT = std::mem::zeroed();
            GetClientRect(edit, &mut client);
            GetWindowRect(edit, &mut bounds);
            assert_eq!(bounds.right-bounds.left-client.right-2*GetSystemMetrics(SM_CXEDGE),
                GetSystemMetrics(SM_CXVSCROLL), "只保留系统滚动条的宽度");
            for step in [SB_LINEDOWN, SB_PAGEDOWN, SB_BOTTOM, SB_PAGEUP, SB_LINEUP, SB_TOP] {
                SendMessageW(edit, WM_VSCROLL, step as usize, 0);
                let line = SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0);
                if step == SB_BOTTOM { assert!(line > 5900); }
                if step == SB_TOP { assert_eq!(line, 0); }
            }
            for _ in 0..20 {
                SendMessageW(edit, WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, 0);
            }
            assert!(SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0) > 0);
            SendMessageW(edit, WM_VSCROLL, SB_TOP as usize, 0);
            assert_ne!(
                GetWindowLongW(edit, GWL_STYLE) as u32 & ES_READONLY as u32,
                0
            );
            SendMessageW(edit, EM_SETSEL, 0, -1);
            let mut selection_end = 0u32;
            SendMessageW(edit, EM_GETSEL, 0, &mut selection_end as *mut _ as isize);
            assert_eq!(selection_end as usize, displayed.encode_utf16().count());
            SendMessageW(edit, WM_CHAR, b'X' as usize, 0);
            assert_eq!(crate::native_dialogs::get_ctrl_text(hwnd, TEXT), displayed,
                "滚动优化不能改变说明框只读行为");
            SendMessageW(edit, EM_SETSEL, 0, 0);
            SendMessageW(edit, EM_LINESCROLL, 0, 10);
            assert!(SendMessageW(edit, EM_GETFIRSTVISIBLELINE, 0, 0) > 0);
            SendMessageW(edit, EM_LINESCROLL, 0, -10);
            crate::dialog_tests::assert_paint_settles(hwnd, "升级对话框");
            SetWindowPos(hwnd, 0, 0, 0, 650, 450, SWP_NOMOVE | SWP_NOZORDER);
            crate::dialog_tests::assert_paint_settles(hwnd, "缩放后的升级对话框");
            set_ctrl_text(hwnd, TEXT, "短说明");
            assert_eq!(GetWindowLongW(edit, GWL_STYLE) as u32 & WS_VSCROLL, 0);
            set_ctrl_text(hwnd, TEXT, &displayed);
            assert_ne!(GetWindowLongW(edit, GWL_STYLE) as u32 & WS_VSCROLL, 0);
            SetWindowPos(hwnd, 0, 0, 0, 430, 310, SWP_NOMOVE | SWP_NOZORDER);
            crate::dialog_tests::assert_paint_settles(hwnd, "缩小后的升级对话框");
            if let Some(path) = std::env::var_os("KSTART_UPDATE_SHOT") {
                crate::dialog_tests::capture(hwnd, std::path::Path::new(&path));
            }
            ShowWindow(GetDlgItem(hwnd, PROGRESS), SW_SHOW);
            (*p).tx
                .send(Event::Progress(Status {
                    phase: kstart::updater::Phase::Downloading,
                    message: "正在下载更新：12.0 / 24.0 MB".into(),
                    downloaded: 12 * 1024 * 1024,
                    total: Some(24 * 1024 * 1024),
                }))
                .unwrap();
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            assert!(crate::native_dialogs::get_ctrl_text(hwnd, TEXT).contains("12.0 / 24.0 MB"));
            assert_eq!(GetWindowLongW(edit, GWL_STYLE) as u32 & WS_VSCROLL, 0,
                "短下载状态隐藏滚动条");
            assert_ne!(IsWindowEnabled(GetDlgItem(hwnd, VIEW_RELEASE)), 0, "下载期间仍应可查看发布页");
            assert_eq!(
                SendMessageW(GetDlgItem(hwnd, PROGRESS), PBM_GETPOS, 0, 0),
                40
            );
            crate::dialog_tests::assert_paint_settles(hwnd, "下载进度窗口");
            if let Some(path) = std::env::var_os("KSTART_UPDATE_SHOT") {
                crate::dialog_tests::capture(
                    hwnd,
                    &std::path::Path::new(&path).with_file_name("update-progress.png"),
                );
            }
            for v in [env!("CARGO_PKG_VERSION"), "0.0.0"] {
                (*p).tx.send(Event::Checked(Ok(metadata(v)))).unwrap();
                SendMessageW(hwnd, WM_TIMER, 1, 0);
                assert_eq!(IsWindowEnabled(GetDlgItem(hwnd, START)), 0);
                assert_ne!(IsWindowEnabled(GetDlgItem(hwnd, VIEW_RELEASE)), 0,
                    "当前版本或旧版本检查结果不应禁用发布页按钮");
            }
            (*p).tx
                .send(Event::Checked(Err("测试网络故障".into())))
                .unwrap();
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            assert!(crate::native_dialogs::get_ctrl_text(hwnd, TEXT).contains("测试网络故障"));
            assert!(!crate::native_dialogs::get_ctrl_text(hwnd, TEXT).contains("已是最新版本"));
            assert_eq!(IsWindowEnabled(GetDlgItem(hwnd, START)), 0);
            assert_ne!(IsWindowEnabled(GetDlgItem(hwnd, VIEW_RELEASE)), 0, "网络失败时仍应可查看发布页");
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert_eq!(IsWindow(hwnd), 0);
        }
    }
    #[test]
    fn numeric_versions() {
        assert!(version("v0.10.0") > version("0.9.9"));
        assert_eq!(version("v0.3.3"), version("0.3.3"));
        assert!(version("0.3.4") > version("0.3.3"));
        assert!(version("0.3.2") < version("0.3.3"));
        for s in [
            "1.2",
            "1.2.3-beta",
            "manual-123",
            "../1.2.3",
            "vv1.2.3",
            "+1.2.3",
            "1.2.18446744073709551616",
        ] {
            assert_eq!(version(s), None);
        }
    }
}
