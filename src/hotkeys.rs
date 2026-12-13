//! 热键记录、全局注册和输出文本。

use crate::{
    targets::{PathMode, TargetKind},
    APP_STATE,
};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, mem, ptr};
use windows_sys::Win32::{
    Foundation::{LocalFree, HWND},
    Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    },
    UI::{
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::{GetForegroundWindow, PostMessageW, WM_APP},
    },
};

pub const WM_SYNC: u32 = WM_APP + 18;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Binding {
    pub enabled: bool,
    pub remark: String,
    #[serde(flatten)]
    pub action: Action,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Shortcut {
        id: String,
    },
    Target {
        kind: TargetKind,
        target: String,
        path_mode: Option<PathMode>,
        args: String,
        work_dir: String,
        work_dir_mode: Option<PathMode>,
    },
    Text {
        encrypted: String,
    },
}

impl Binding {
    pub fn shortcut(id: &str) -> Self {
        Self {
            enabled: true,
            remark: String::new(),
            action: Action::Shortcut { id: id.into() },
        }
    }

    pub fn legacy(value: &str) -> Self {
        if value.starts_with("sc_") || value.is_empty() {
            return Self::shortcut(value);
        }
        let kind = TargetKind::infer(std::path::Path::new(""), value);
        let remark = match value {
            "/AH/" => "激活/隐藏快速启动",
            "/Search/" => "打开搜索窗口",
            _ => "",
        };
        Self {
            enabled: true,
            remark: remark.into(),
            action: Action::target(kind, value.into(), String::new(), String::new()),
        }
    }

    pub fn references(&self, id: &str) -> bool {
        matches!(&self.action, Action::Shortcut { id: current } if current == id)
    }
}

impl Action {
    pub fn target(kind: TargetKind, target: String, args: String, work_dir: String) -> Self {
        let path_mode = kind.path_mode(&target);
        let work_dir_mode = TargetKind::Folder.path_mode(&work_dir);
        Self::Target {
            kind,
            target,
            path_mode,
            args,
            work_dir,
            work_dir_mode,
        }
    }

    pub fn caption(&self) -> &str {
        match self {
            Self::Shortcut { id } => id,
            Self::Target { target, .. } => target,
            Self::Text { .. } => "输出文本",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub modifiers: u32,
    pub vk: u16,
}

const MODIFIERS: [(&str, u32); 4] = [
    ("Ctrl", MOD_CONTROL),
    ("Alt", MOD_ALT),
    ("Shift", MOD_SHIFT),
    ("Win", MOD_WIN),
];

const SPECIAL: &[(&str, u16)] = &[
    ("Space", VK_SPACE),
    ("Tab", VK_TAB),
    ("Enter", VK_RETURN),
    ("Esc", VK_ESCAPE),
    ("Backspace", VK_BACK),
    ("Delete", VK_DELETE),
    ("Insert", VK_INSERT),
    ("Up", VK_UP),
    ("Down", VK_DOWN),
    ("Left", VK_LEFT),
    ("Right", VK_RIGHT),
    ("Home", VK_HOME),
    ("End", VK_END),
    ("Page Up", VK_PRIOR),
    ("Page Down", VK_NEXT),
    ("`", VK_OEM_3),
    ("Minus", VK_OEM_MINUS),
    ("Equals", VK_OEM_PLUS),
    ("Comma", VK_OEM_COMMA),
    ("Period", VK_OEM_PERIOD),
    ("Slash", VK_OEM_2),
    ("Semicolon", VK_OEM_1),
    ("Quote", VK_OEM_7),
    ("Left Bracket", VK_OEM_4),
    ("Right Bracket", VK_OEM_6),
    ("Backslash", VK_OEM_5),
];

impl Key {
    pub fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split('+').map(str::trim).peekable();
        let mut modifiers = 0;
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                let name = part.to_ascii_uppercase();
                let vk = match name.as_bytes() {
                    [ch] if ch.is_ascii_alphanumeric() => *ch as u16,
                    _ => SPECIAL
                        .iter()
                        .find(|(label, _)| label.eq_ignore_ascii_case(part))
                        .map(|(_, vk)| *vk)
                        .or_else(|| {
                            name.strip_prefix('F')?
                                .parse::<u16>()
                                .ok()
                                .filter(|n| (1..=24).contains(n))
                                .map(|n| VK_F1 + n - 1)
                        })?,
                };
                return Some(Self { modifiers, vk });
            }
            let bits = MODIFIERS
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(part))?
                .1;
            if modifiers & bits != 0 {
                return None;
            }
            modifiers |= bits;
        }
        None
    }

    pub fn name(self) -> Option<String> {
        let mut parts: Vec<String> = MODIFIERS
            .iter()
            .filter(|(_, bits)| self.modifiers & bits != 0)
            .map(|(name, _)| (*name).into())
            .collect();
        let vk = self.vk;
        let suffix = if matches!(vk, 0x30..=0x39 | 0x41..=0x5a) {
            char::from(vk as u8).to_string()
        } else if (VK_F1..=VK_F24).contains(&vk) {
            format!("F{}", vk - VK_F1 + 1)
        } else {
            SPECIAL.iter().find(|(_, key)| *key == vk)?.0.into()
        };
        parts.push(suffix);
        Some(parts.join("+"))
    }
}

thread_local! {
    static REGISTERED: RefCell<Vec<(i32, Key)>> = const { RefCell::new(Vec::new()) };
}

pub unsafe fn sync(hwnd: HWND) {
    let keys = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let app = guard.as_ref()?;
        Some(
            app.hotkey_cfg
                .bindings
                .iter()
                .filter(|(_, binding)| app.user_cfg.enable_hotkey && binding.enabled)
                .filter_map(|(name, _)| Key::parse(name))
                .collect::<Vec<_>>(),
        )
    });
    let Some(keys) = keys else {
        return;
    };
    REGISTERED.with_borrow_mut(|registered| {
        registered.retain(|(id, key)| {
            if keys.contains(key) {
                true
            } else {
                UnregisterHotKey(hwnd, *id);
                false
            }
        });
        for key in keys {
            if registered.iter().any(|(_, current)| *current == key) {
                continue;
            }
            if let Some(id) = (1..=0xbfff).find(|id| !registered.iter().any(|(used, _)| used == id))
            {
                if RegisterHotKey(hwnd, id, key.modifiers | MOD_NOREPEAT, key.vk as u32) != 0 {
                    registered.push((id, key));
                } else {
                    eprintln!(
                        "注册热键 {} 失败：{}",
                        key.name().unwrap_or_default(),
                        std::io::Error::last_os_error()
                    );
                }
            }
        }
    });
}

pub fn is_registered(name: &str) -> bool {
    Key::parse(name).is_some_and(|key| {
        REGISTERED.with_borrow(|keys| keys.iter().any(|(_, candidate)| *candidate == key))
    })
}

pub unsafe fn clear(hwnd: HWND) {
    REGISTERED.with_borrow_mut(|keys| {
        for (id, _) in keys.drain(..) {
            UnregisterHotKey(hwnd, id);
        }
    });
}

pub fn changed(hwnd: HWND) {
    if hwnd != 0 {
        unsafe {
            PostMessageW(hwnd, WM_SYNC, 0, 0);
        }
    }
}

pub unsafe fn dispatch(hwnd: HWND, id: i32, reported: Key) {
    if IsWindowEnabled(hwnd) == 0 || !REGISTERED.with_borrow(|keys| keys.contains(&(id, reported)))
    {
        return;
    }
    let action = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let app = guard.as_ref()?;
        if !app.user_cfg.enable_hotkey || app.user_cfg.startup_lock {
            return None;
        }
        app.hotkey_cfg
            .bindings
            .iter()
            .find(|(name, binding)| binding.enabled && Key::parse(name) == Some(reported))
            .filter(|(_, binding)| app.modal_hwnd == 0
                || matches!(app.modal, crate::renderer::ActiveModal::Search(_))
                || matches!(&binding.action, Action::Target { kind: TargetKind::Launcher, target, .. }
                    if target == "/Search/"))
            .map(|(_, binding)| {
                (
                    binding.action.clone(),
                    app.base_dir.clone(),
                    app.user_cfg.advanced.clone(),
                )
            })
    });
    let Some((action, base, settings)) = action else {
        return;
    };
    match action {
        Action::Shortcut { id } => {
            let item = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().ok()?;
                if id == "recent_button" { return guard.as_ref()?.user_cfg.recent_item.clone(); }
                guard
                    .as_ref()?
                    .categories
                    .iter()
                    .flat_map(|cat| &cat.groups)
                    .flat_map(|group| &group.items)
                    .find(|item| item.id == id)
                    .cloned()
            });
            if let Some(item) = item {
                crate::launch_shortcut(&item, hwnd);
            }
        }
        Action::Target {
            kind,
            target,
            args,
            work_dir,
            ..
        } => {
            crate::launch_typed_target(kind, &target, &args, &work_dir, hwnd, &base, &settings);
        }
        Action::Text { encrypted } => {
            let foreground = GetForegroundWindow();
            if foreground != 0 && foreground != hwnd {
                if let Some(text) = decrypt(&encrypted) {
                    queue_text(hwnd, foreground, text, reported);
                }
            }
        }
    }
}

fn protect(bytes: &[u8], decrypt: bool) -> Option<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().ok()?,
        pbData: bytes.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    };
    unsafe {
        let ok = if decrypt {
            CryptUnprotectData(
                &input,
                ptr::null_mut(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptProtectData(
                &input,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pbData.is_null() {
            return None;
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Some(result)
    }
}

pub fn encrypt(text: &str) -> Option<String> {
    Some(
        protect(text.as_bytes(), false)?
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
    )
}

pub fn decrypt(hex: &str) -> Option<String> {
    if !hex.is_ascii() || hex.len() % 2 != 0 {
        return None;
    }
    let bytes = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    String::from_utf8(protect(&bytes, true)?).ok()
}

pub const CONTROLS: &[(&str, &str, u16)] = &[
    ("回车", "Enter", VK_RETURN),
    ("空格", "Space", VK_SPACE),
    ("Tab", "Tab", VK_TAB),
    ("Esc", "Esc", VK_ESCAPE),
    ("Delete", "Delete", VK_DELETE),
    ("↑", "Up", VK_UP),
    ("↓", "Down", VK_DOWN),
    ("←", "Left", VK_LEFT),
    ("→", "Right", VK_RIGHT),
    ("Home", "Home", VK_HOME),
    ("End", "End", VK_END),
    ("Page Up", "Page Up", VK_PRIOR),
    ("Page Down", "Page Down", VK_NEXT),
];

struct PendingText {
    foreground: HWND,
    text: String,
    key: Key,
    expiry: std::time::Instant,
}

thread_local! {
    static PENDING_TEXT: RefCell<Option<PendingText>> = const { RefCell::new(None) };
}

pub const TEXT_TIMER: usize = 19;

unsafe fn queue_text(hwnd: HWND, foreground: HWND, text: String, key: Key) {
    PENDING_TEXT.set(Some(PendingText {
        foreground,
        text,
        key,
        expiry: std::time::Instant::now() + std::time::Duration::from_secs(3),
    }));
    if windows_sys::Win32::UI::WindowsAndMessaging::SetTimer(hwnd, TEXT_TIMER, 20, None) == 0 {
        PENDING_TEXT.set(None);
    }
}

pub unsafe fn output_text(hwnd: HWND) {
    let permitted = IsWindowEnabled(hwnd) != 0
        && APP_STATE.with(|cell| {
            cell.try_borrow()
                .ok()
                .and_then(|guard| {
                    guard.as_ref().map(|app| {
                        app.user_cfg.enable_hotkey
                            && !app.user_cfg.startup_lock
                            && app.modal_hwnd == 0
                    })
                })
                .unwrap_or(false)
        });
    let ready = PENDING_TEXT.with_borrow(|pending| {
        pending.as_ref().map(|pending| {
            let down = |vk| GetAsyncKeyState(vk as i32) < 0;
            if !permitted
                || GetForegroundWindow() != pending.foreground
                || std::time::Instant::now() >= pending.expiry
            {
                None
            } else {
                Some(
                    ![
                        pending.key.vk,
                        VK_CONTROL,
                        VK_SHIFT,
                        VK_MENU,
                        VK_LWIN,
                        VK_RWIN,
                    ]
                    .into_iter()
                    .any(down),
                )
            }
        })
    });
    if ready == Some(Some(false)) {
        return;
    }
    windows_sys::Win32::UI::WindowsAndMessaging::KillTimer(hwnd, TEXT_TIMER);
    if let Some(pending) = PENDING_TEXT.take().filter(|_| ready == Some(Some(true))) {
        let events = text_events(&pending.text);
        if !events.is_empty() {
            SendInput(
                events.len() as u32,
                events.as_ptr(),
                mem::size_of::<INPUT>() as i32,
            );
        }
    }
}

fn text_events(mut text: &str) -> Vec<INPUT> {
    let pair = |vk, scan, flags| {
        [flags, flags | KEYEVENTF_KEYUP].map(|dw_flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: dw_flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        })
    };
    let mut events = Vec::new();
    while !text.is_empty() {
        if let Some(token) = text.strip_prefix('{').and_then(|rest| rest.split_once('}')) {
            if let Some((_, _, vk)) = CONTROLS.iter().find(|(_, name, _)| *name == token.0) {
                let extended = matches!(
                    *vk,
                    VK_DELETE
                        | VK_UP
                        | VK_DOWN
                        | VK_LEFT
                        | VK_RIGHT
                        | VK_HOME
                        | VK_END
                        | VK_PRIOR
                        | VK_NEXT
                );
                events.extend(pair(
                    *vk,
                    0,
                    if extended { KEYEVENTF_EXTENDEDKEY } else { 0 },
                ));
                text = token.1;
                continue;
            }
        }
        let ch = text.chars().next().unwrap();
        text = &text[ch.len_utf8()..];
        match ch {
            '\r' if text.starts_with('\n') => {}
            '\r' | '\n' => events.extend(pair(VK_RETURN, 0, 0)),
            '\t' => events.extend(pair(VK_TAB, 0, 0)),
            _ => {
                for unit in ch.encode_utf16(&mut [0; 2]) {
                    events.extend(pair(0, *unit, KEYEVENTF_UNICODE));
                }
            }
        }
    }
    events
}
#[cfg(test)]
mod search_window_tests {
    use super::*;
    #[test]
    fn search_hotkey_preserves_main_visibility_when_requested() {
        let Some(base) = std::env::var_os("KSTART_SEARCH_HOTKEY_UI_BASE") else { return; };
        unsafe {
            use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::GetWindowRgn,
                System::LibraryLoader::GetModuleHandleW, UI::Controls::*, UI::WindowsAndMessaging::*};
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES,
            });
            let mut app=crate::AppState::new(base.into(),crate::renderer::ActivePopupMenu::None).unwrap();
            app.user_cfg.enable_hotkey=true; app.user_cfg.startup_lock=false;
            app.hotkey_cfg.bindings.clear();
            let search=Key::parse("Ctrl+Alt+F11").unwrap();
            let hide=Key::parse("Ctrl+Alt+F12").unwrap();
            app.hotkey_cfg.bindings.push(("Ctrl+Alt+F11".into(),Binding::legacy("/Search/")));
            app.hotkey_cfg.bindings.push(("Ctrl+Alt+F12".into(),Binding::legacy("/AH/")));
            APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap()=Some(app));
            let instance=GetModuleHandleW(std::ptr::null());
            let class=crate::to_wide("KStartSearchHotkeyTest");
            RegisterClassW(&WNDCLASSW { lpfnWndProc:Some(DefWindowProcW),hInstance:instance,
                lpszClassName:class.as_ptr(),..std::mem::zeroed() });
            let modal_class=crate::to_wide(crate::MODAL_CLASS_NAME);
            RegisterClassW(&WNDCLASSW { lpfnWndProc:Some(crate::modal_wnd_proc),hInstance:instance,
                lpszClassName:modal_class.as_ptr(),..std::mem::zeroed() });
            let native_class=crate::to_wide(crate::NATIVE_MODAL_CLASS_NAME);
            RegisterClassW(&WNDCLASSW { lpfnWndProc:Some(crate::native_modal_wnd_proc),hInstance:instance,
                lpszClassName:native_class.as_ptr(),..std::mem::zeroed() });
            let main=CreateWindowExW(0,class.as_ptr(),class.as_ptr(),WS_OVERLAPPEDWINDOW,
                40,40,440,700,0,0,instance,std::ptr::null());
            assert_ne!(main,0);
            APP_STATE.with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd=main);
            REGISTERED.with_borrow_mut(|keys| *keys=vec![(1,search),(2,hide)]);
            for state in [SW_HIDE,SW_MINIMIZE,SW_SHOWNORMAL] {
                ShowWindow(main,state);
                let before=(IsWindowVisible(main),IsIconic(main));
                dispatch(main,1,search);
                let dialog=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
                assert_ne!(dialog,0);
                assert_ne!(IsWindowVisible(dialog),0);
                assert_eq!(GetWindow(dialog,GW_OWNER),0,"搜索应独立于主窗口");
                assert_eq!((IsWindowVisible(main),IsIconic(main)),before,"搜索不能改变主窗口显隐状态");
                crate::dialog_tests::assert_paint_settles(dialog,"hotkey-search");
                if state==SW_SHOWNORMAL {
                    // 搜索期间鼠标停在主界面内；关闭后不应被当成刚移入而抢焦点。
                    APP_STATE.with(|cell|cell.try_borrow_mut().unwrap().as_mut().unwrap()
                        .user_cfg.advanced.set(crate::Setting::FocusOnHover,"1".into()));
                    SetCursorPos(60,100);
                    crate::advanced_window::tick(main);
                    let target=CreateWindowExW(0,class.as_ptr(),class.as_ptr(),WS_OVERLAPPEDWINDOW|WS_VISIBLE,
                        800,40,200,200,0,0,instance,std::ptr::null());
                    SetForegroundWindow(target);
                    crate::close_modal_window();
                    let foreground=GetForegroundWindow();
                    crate::advanced_window::tick(main);
                    assert_eq!(GetForegroundWindow(),foreground,"关闭搜索不能因陈旧悬停状态激活主窗口");
                    DestroyWindow(target);
                    dispatch(main,1,search);
                    let dialog=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
                    SetForegroundWindow(dialog);
                    crate::close_modal_window();
                    assert_ne!(GetForegroundWindow(),main,"销毁前台搜索时不能激活主窗口");
                    assert_ne!(IsWindowEnabled(main),0,"主窗口必须恢复可交互");
                    dispatch(main,1,search);
                }
                let dialog=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
                let query = GetDlgItem(dialog, crate::search_dialog::ID_QUERY);
                let keyword=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap()
                    .categories.iter().flat_map(|c|&c.groups).flat_map(|g|&g.items).next().unwrap().name.clone());
                crate::native_dialogs::set_ctrl_text(dialog, crate::search_dialog::ID_QUERY, &keyword);
                crate::search_dialog::set_scope(dialog,crate::search::SearchScope::All);
                crate::refresh_search_dialog(dialog);
                let results=GetDlgItem(dialog,crate::search_dialog::ID_RESULTS);
                let count=SendMessageW(results,LB_GETCOUNT,0,0);
                assert!(count>0,"必须用实际匹配结果检查保留状态");
                let selected=SendMessageW(results,LB_GETCURSEL,0,0);
                for window_state in [SW_SHOWNORMAL, SW_MINIMIZE, SW_SHOWMAXIMIZED] {
                    ShowWindow(dialog, window_state);
                    dispatch(main,1,search);
                    let current=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
                    assert_eq!(current,dialog,"重复搜索快捷键必须复用原窗口");
                    assert_eq!(IsIconic(dialog),0);
                    assert_eq!(IsZoomed(dialog)!=0,window_state==SW_SHOWMAXIMIZED,"复用应保留最大化状态");
                    assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus(),query);
                    assert_eq!(crate::native_dialogs::get_ctrl_text(dialog,crate::search_dialog::ID_QUERY),keyword);
                    assert_eq!(SendMessageW(results,LB_GETCOUNT,0,0),count);
                    assert_eq!(SendMessageW(results,LB_GETCURSEL,0,0),selected);
                }
                crate::show_centered_modal(crate::renderer::ActiveModal::About);
                let about=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
                dispatch(main,1,search);
                assert_eq!(APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd),dialog);
                assert_ne!(IsWindow(about),0,"唤回搜索不能关闭其他独立窗口");
                crate::activate_modal_window(about);
                crate::close_modal_window();
                crate::activate_modal_window(dialog);
                if state==SW_SHOWNORMAL {
                    SetForegroundWindow(dialog);
                    dispatch(main,2,hide);
                    assert!(IsWindowVisible(main)==0 || IsIconic(main)!=0,"搜索打开时主窗口隐藏快捷键仍应生效");
                    assert_ne!(IsWindowVisible(dialog),0,"隐藏主窗口不应隐藏搜索");
                }
                crate::close_modal_window();
            }
            REGISTERED.with_borrow_mut(|keys|keys.clear());
            DestroyWindow(main);
            // 使用真实主窗口过程验证搜索共存时的贴边裁剪和连续鼠标展开。
            let class=crate::to_wide("KStartSearchDockRegression");
            RegisterClassW(&WNDCLASSW { lpfnWndProc:Some(crate::main_wnd_proc),hInstance:instance,
                lpszClassName:class.as_ptr(),..std::mem::zeroed() });
            let (width,height)=APP_STATE.with(|cell| {
                let mut guard=cell.try_borrow_mut().unwrap();
                let app=guard.as_mut().unwrap();
                app.advanced_window=crate::advanced_window::Runtime::default();
                app.user_cfg.advanced=crate::advanced::AdvancedSettings::default();
                app.user_cfg.advanced.set(crate::Setting::AutoHide,"1".into());
                app.user_cfg.advanced.set(crate::Setting::HideDelay,"0".into());
                app.user_cfg.advanced.set(crate::Setting::ShowDelay,"0".into());
                app.user_cfg.advanced.set(crate::Setting::FocusOnHover,"0".into());
                (app.user_cfg.window_width,app.user_cfg.window_height)
            });
            let mut work:RECT=std::mem::zeroed();
            SystemParametersInfoW(SPI_GETWORKAREA,0,&mut work as *mut _ as *mut _,0);
            let main=CreateWindowExW(0,class.as_ptr(),class.as_ptr(),WS_POPUP|WS_VISIBLE,
                work.left,work.top+30,width,height,0,0,instance,std::ptr::null());
            APP_STATE.with(|cell|cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd=main);
            crate::show_centered_modal(crate::renderer::ActiveModal::Search(crate::SearchDialogState::new(String::new())));
            let dialog=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
            let shots=APP_STATE.with(|cell|cell.try_borrow().unwrap().as_ref().unwrap().base_dir.join("search-shots"));
            std::fs::create_dir_all(&shots).unwrap();
            for cycle in 0..3 {
                crate::advanced_window::tick_at(main,windows_sys::Win32::Foundation::POINT { x:work.left+20,y:work.top+80 });
                crate::advanced_window::tick_at(main,windows_sys::Win32::Foundation::POINT { x:work.right-10,y:work.bottom-10 });
                let region=windows_sys::Win32::Graphics::Gdi::CreateRectRgn(0,0,0,0);
                let mut bounds:RECT=std::mem::zeroed();
                GetWindowRgn(main,region);
                windows_sys::Win32::Graphics::Gdi::GetRgnBox(region,&mut bounds);
                assert!(bounds.right-bounds.left<=3,"搜索期间主窗口应正常贴边收起：实际区域宽 {}，周期 {}",bounds.right-bounds.left,cycle);
                crate::advanced_window::tick_at(main,windows_sys::Win32::Foundation::POINT { x:work.left+1,y:work.top+80 });
                GetWindowRgn(main,region);
                windows_sys::Win32::Graphics::Gdi::GetRgnBox(region,&mut bounds);
                windows_sys::Win32::Graphics::Gdi::DeleteObject(region);
                assert!(bounds.right-bounds.left>3,"搜索期间鼠标移入边缘必须展开主窗口");
                crate::dialog_tests::assert_paint_settles(main,"搜索共存贴边展开");
                assert_ne!(IsWindowVisible(dialog),0);
                if cycle==2 {
                    crate::dialog_tests::capture(main,&shots.join("main-expanded.png"));
                    crate::dialog_tests::capture(dialog,&shots.join("search.png"));
                    crate::dialog_tests::capture_full(dialog,&shots.join("search-title-icon.png"));
                }
            }
            // 从真实搜索结果启动隔离的测试软件，并核对最终前台窗口。
            let target_script=shots.join("launch-target.ps1");
            std::fs::write(&target_script,r#"
Add-Type -AssemblyName System.Windows.Forms
$form = New-Object System.Windows.Forms.Form
$form.Text = 'KStartSearchLaunchRegression'
$form.Width = 320
$form.Height = 180
$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 10000
$timer.Add_Tick({ $form.Close() })
$timer.Start()
$form.Add_Shown({ $form.Activate() })
[void]$form.ShowDialog()
$timer.Dispose()
$form.Dispose()
"#).unwrap();
            let keyword=APP_STATE.with(|cell| {
                let mut guard=cell.try_borrow_mut().unwrap();
                let app=guard.as_mut().unwrap();
                app.user_cfg.startup_lock=false;
                app.user_cfg.advanced.set(crate::Setting::AfterLaunch,"0".into());
                let item=app.categories.iter_mut().flat_map(|c|&mut c.groups)
                    .flat_map(|g|&mut g.items).next().unwrap();
                item.target_kind=TargetKind::File;
                item.target_path=std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                    .join("System32/WindowsPowerShell/v1.0/powershell.exe").to_string_lossy().into_owned();
                item.args=format!("-NoProfile -WindowStyle Hidden -ExecutionPolicy Bypass -File \"{}\"",target_script.display());
                item.minimize_on_run=false;
                item.name.clone()
            });
            crate::native_dialogs::set_ctrl_text(dialog,crate::search_dialog::ID_QUERY,&keyword);
            crate::search_dialog::set_scope(dialog,crate::search::SearchScope::All);
            crate::refresh_search_dialog(dialog);
            // 后台启动的测试进程不会像真实快捷键那样获得前台权限，先建立验收前提。
            let current_thread=windows_sys::Win32::System::Threading::GetCurrentThreadId();
            let foreground_thread=GetWindowThreadProcessId(GetForegroundWindow(),std::ptr::null_mut());
            let attached=foreground_thread!=0 && foreground_thread!=current_thread
                && windows_sys::Win32::System::Threading::AttachThreadInput(current_thread,foreground_thread,1)!=0;
            SetForegroundWindow(dialog);
            if attached { windows_sys::Win32::System::Threading::AttachThreadInput(current_thread,foreground_thread,0); }
            assert_eq!(GetForegroundWindow(),dialog,"启动验收前搜索窗口必须已在前台");
            crate::open_search_result(dialog);
            assert_eq!(IsWindow(dialog),0,"执行结果后关闭搜索");
            assert_ne!(GetForegroundWindow(),main,"启动软件时主窗口不能抢到前台");
            let deadline=std::time::Instant::now()+std::time::Duration::from_secs(8);
            let title=crate::to_wide("KStartSearchLaunchRegression");
            let mut target=0;
            while std::time::Instant::now()<deadline {
                target=FindWindowW(std::ptr::null(),title.as_ptr());
                if target!=0 && GetForegroundWindow()==target { break; }
                let mut message:MSG=std::mem::zeroed();
                while PeekMessageW(&mut message,0,0,0,PM_REMOVE)!=0 {
                    TranslateMessage(&message); DispatchMessageW(&message);
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let focused=target!=0 && GetForegroundWindow()==target;
            let visible=target!=0 && IsWindowVisible(target)!=0;
            if target!=0 { SendMessageW(target,WM_CLOSE,0,0); }
            assert!(target!=0,"通过搜索启动的测试软件应创建窗口");
            assert!(focused,"通过搜索启动的软件应获得前台焦点（测试窗口可见：{visible}）");
            crate::advanced_window::remove_tray(main);
            DestroyWindow(main);
            APP_STATE.with(|cell|*cell.try_borrow_mut().unwrap()=None);
        }
    }
}
