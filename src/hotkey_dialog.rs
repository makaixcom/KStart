//! 热键管理、单条编辑、系统功能选择和文本输出窗口。

use crate::{
    config::HotkeyConfig,
    hotkeys::{self, Action, Binding, Key},
    native_dialogs::{blit_surface_on_bg, create_ctrl, get_ctrl_text, set_ctrl_text},
    skin_assets::RgbaSurface,
    targets::{self, PathMode, TargetKind},
    to_wide, APP_STATE,
};
use std::{cell::RefCell, mem, path::PathBuf, ptr, rc::Rc, sync::OnceLock};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::*,
        Input::KeyboardAndMouse::*,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const LIST: i32 = 1301;
const ADD: i32 = 1302;
const DELETE: i32 = 1303;
const MODIFY: i32 = 1304;
const FILTER: i32 = 1305;
const STATUS: i32 = 1306;
const KEY: i32 = 1311;
const LINK: i32 = 1312;
const ARGS: i32 = 1313;
const START: i32 = 1314;
const REMARK: i32 = 1315;
const CONVERT: i32 = 1316;
const FILE: i32 = 1320;
const FOLDER: i32 = 1321;
const SYSTEM: i32 = 1322;
const TEXT: i32 = 1323;
const WEB: i32 = 1324;
const PICK: i32 = 1325;
const CONTROLS: i32 = 1330;
const TEXT_BODY: i32 = 1331;
const TAB: i32 = 1340;
const SYSTEM_LIST: i32 = 1341;
const SYSTEM_REPEAT: i32 = 1342;

const FILTERS: &[&str] = &[
    "所有",
    "文件",
    "文件夹",
    "系统功能",
    "浏览器链接",
    "快速启动",
    "文本",
    "无效",
];
const ICONS: [(i32, &[u8], &str); 4] = [
    (
        FILE,
        crate::optional_icons::CTX_ADD_FILE,
        "添加文件",
    ),
    (
        FOLDER,
        crate::optional_icons::CTX_ADD_DIR,
        "添加文件夹",
    ),
    (
        SYSTEM,
        crate::optional_icons::CTX_ADD_SYS,
        "系统功能",
    ),
    (
        TEXT,
        crate::optional_icons::IM_EDIT,
        "热键输出文本",
    ),
];

struct Manager {
    main: HWND,
    base: PathBuf,
    config: HotkeyConfig,
    filter: usize,
    visible: Vec<usize>,
}

struct Editor {
    base: PathBuf,
    key: String,
    action: Option<Action>,
    remark: String,
    enabled: bool,
    initial_link: String,
    initial_args: String,
    initial_start: String,
    used_keys: Vec<Key>,
    selected_kind: Option<TargetKind>,
    path_mode: PathMode,
}

enum Dialog {
    Manager(Manager),
    Editor(Editor),
    Text(String),
    System {
        tab: usize,
        selected: Option<Choice>,
        destination: Option<(usize, usize)>,
    },
}

type DialogState = RefCell<(Dialog, (i32, i32))>;
thread_local! {
    static MANAGER_WINDOW: RefCell<Option<(HWND, Rc<DialogState>)>> = const { RefCell::new(None) };
}

pub(crate) fn manager_window() -> HWND {
    MANAGER_WINDOW.with_borrow(|window| window.as_ref().map_or(0, |(hwnd, _)| *hwnd))
}

pub(crate) unsafe fn handle_message(message: &MSG) -> bool {
    let hwnd = manager_window();
    hwnd != 0 && IsWindowEnabled(hwnd) != 0 && IsDialogMessageW(hwnd, message) != 0
}

pub fn open(shortcut: Option<&str>) {
    let snapshot = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let app = guard.as_ref()?;
        if app.user_cfg.startup_lock {
            return None;
        }
        Some(Manager {
            main: app.main_hwnd,
            base: app.base_dir.clone(),
            config: app.hotkey_cfg.clone(),
            filter: 0,
            visible: Vec::new(),
        })
    });
    let Some(mut manager) = snapshot else {
        return;
    };
    unsafe {
        if let Some(id) = shortcut {
            let existing = manager
                .config
                .bindings
                .iter()
                .position(|(_, binding)| binding.references(id));
            edit(manager.main, &mut manager, existing, Some(id));
        } else {
            open_manager(manager);
        }
    }
}

unsafe fn dialog_template(title: &str) -> Vec<u16> {
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_THICKFRAME | DS_CENTER as u32;
    let mut template = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        0,
        0,
        0,
        100,
        100,
        0,
        0,
    ];
    template.extend(to_wide(title));
    template
}

unsafe fn open_manager(manager: Manager) {
    let existing = manager_window();
    if existing != 0 {
        if IsWindowEnabled(existing) != 0 {
            SetForegroundWindow(existing);
        } else {
            let editor = GetLastActivePopup(existing);
            if editor != existing && IsWindowVisible(editor) != 0 {
                SetForegroundWindow(editor);
            }
        }
        return;
    }
    let template = dialog_template("热键管理");
    let state = Rc::new(RefCell::new((Dialog::Manager(manager), (576, 500))));
    let hwnd = CreateDialogIndirectParamW(
        GetModuleHandleW(ptr::null()), template.as_ptr().cast(), 0,
        Some(dialog_proc), Rc::as_ptr(&state) as LPARAM,
    );
    if hwnd != 0 {
        MANAGER_WINDOW.with_borrow_mut(|window| *window = Some((hwnd, state)));
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

unsafe fn show(owner: HWND, title: &str, size: (i32, i32), dialog: Dialog) -> Option<Dialog> {
    let template = dialog_template(title);
    let state = RefCell::new((dialog, size));
    let result = crate::dialog_lifecycle::show_modal(
        GetModuleHandleW(ptr::null()),
        template.as_ptr().cast(),
        owner,
        Some(dialog_proc),
        &state as *const _ as LPARAM,
    );
    (result == IDOK as isize).then(|| state.into_inner().0)
}

unsafe fn center(hwnd: HWND, (width, height): (i32, i32)) {
    let mut bounds = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    AdjustWindowRectEx(
        &mut bounds,
        GetWindowLongW(hwnd, GWL_STYLE) as u32,
        0,
        GetWindowLongW(hwnd, GWL_EXSTYLE) as u32,
    );
    let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    let mut info: MONITORINFO = mem::zeroed();
    info.cbSize = mem::size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(monitor, &mut info);
    let work = info.rcWork;
    let w = bounds.right - bounds.left;
    let h = bounds.bottom - bounds.top;
    SetWindowPos(
        hwnd,
        0,
        work.left + ((work.right - work.left - w) / 2).max(0),
        work.top + ((work.bottom - work.top - h) / 2).max(0),
        w,
        h,
        SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

unsafe fn font() -> HFONT {
    GetStockObject(DEFAULT_GUI_FONT) as HFONT
}

unsafe fn button(hwnd: HWND, id: i32, label: &str, x: i32, y: i32, width: i32) -> HWND {
    let control = create_ctrl(
        hwnd,
        font(),
        "BUTTON",
        label,
        0,
        WS_TABSTOP
            | if id == IDOK {
                BS_DEFPUSHBUTTON as u32
            } else {
                0
            },
        x,
        y,
        width,
        24,
        id,
    );
    control
}

unsafe fn label(hwnd: HWND, id: i32, text: &str, x: i32, y: i32, width: i32) {
    create_ctrl(hwnd, font(), "STATIC", text, 0, 0, x, y, width, 19, id);
}

unsafe fn field(hwnd: HWND, id: i32, caption: &str, value: &str, y: i32, width: i32) -> HWND {
    label(hwnd, -1, caption, 15, y + 3, 40);
    create_ctrl(
        hwnd,
        font(),
        "EDIT",
        value,
        WS_EX_CLIENTEDGE,
        WS_TABSTOP | ES_AUTOHSCROLL as u32,
        58,
        y,
        width,
        22,
        id,
    )
}

unsafe fn populate_manager(hwnd: HWND, manager: &mut Manager) {
    for (index, (title, id)) in [
        ("添加(&A)", ADD),
        ("删除(&D)", DELETE),
        ("修改(&M)", MODIFY),
        ("退出(&X)", IDCANCEL),
    ]
    .into_iter()
    .enumerate()
    {
        button(hwnd, id, title, 14 + index as i32 * 72, 14, 66);
    }
    let filter = create_ctrl(
        hwnd,
        font(),
        "LISTBOX",
        "",
        WS_EX_CLIENTEDGE,
        WS_TABSTOP
            | LBS_NOTIFY as u32
            | LBS_NOINTEGRALHEIGHT as u32
            | LBS_OWNERDRAWFIXED as u32
            | LBS_HASSTRINGS as u32,
        14,
        55,
        104,
        408,
        FILTER,
    );
    SendMessageW(filter, LB_SETITEMHEIGHT, 0, 21);
    for title in FILTERS {
        add_list_item(filter, title);
    }
    SendMessageW(filter, LB_SETCURSEL, 0, 0);
    let list = create_ctrl(
        hwnd,
        font(),
        "SysListView32",
        "",
        WS_EX_CLIENTEDGE,
        WS_TABSTOP | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
        128,
        55,
        434,
        408,
        LIST,
    );
    SendMessageW(
        list,
        LVM_SETEXTENDEDLISTVIEWSTYLE,
        0,
        (LVS_EX_FULLROWSELECT | LVS_EX_GRIDLINES | LVS_EX_CHECKBOXES | LVS_EX_DOUBLEBUFFER)
            as LPARAM,
    );
    for (index, (title, width)) in [("热键", 90), ("链接", 198), ("备注", 136)]
        .into_iter()
        .enumerate()
    {
        let mut text = to_wide(title);
        let mut column: LVCOLUMNW = mem::zeroed();
        column.mask = LVCF_TEXT | LVCF_WIDTH;
        column.cx = width;
        column.pszText = text.as_mut_ptr();
        SendMessageW(
            list,
            LVM_INSERTCOLUMNW,
            index,
            &column as *const _ as LPARAM,
        );
    }
    label(hwnd, STATUS, "", 14, 475, 548);
    refresh(hwnd, manager, None);
}

fn shortcut_info(id: &str) -> Option<(TargetKind, String, String, String, String)> {
    APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let item = guard
            .as_ref()?
            .categories
            .iter()
            .flat_map(|category| &category.groups)
            .flat_map(|group| &group.items)
            .find(|item| item.id == id)?;
        Some((
            item.target_kind,
            item.target_path.clone(),
            item.args.clone(),
            item.work_dir.clone(),
            item.name.clone(),
        ))
    })
}

fn describe(binding: &Binding) -> (usize, String, String) {
    let (kind, link, name) = match &binding.action {
        Action::Shortcut { id } => match shortcut_info(id) {
            Some((kind, target, _, _, name)) => (kind, target, name),
            None => return (7, id.clone(), binding.remark.clone()),
        },
        Action::Target { kind, target, .. } => (*kind, target.clone(), String::new()),
        Action::Text { .. } => return (6, "输出文本".into(), binding.remark.clone()),
    };
    let filter = match kind {
        TargetKind::File => 1,
        TargetKind::Folder => 2,
        TargetKind::System => 3,
        TargetKind::Web => 4,
        TargetKind::Launcher => 5,
    };
    (
        filter,
        link,
        if binding.remark.is_empty() {
            name
        } else {
            binding.remark.clone()
        },
    )
}

unsafe fn refresh(hwnd: HWND, manager: &mut Manager, selected: Option<usize>) {
    let list = GetDlgItem(hwnd, LIST);
    SendMessageW(list, WM_SETREDRAW, 0, 0);
    RemovePropW(list,to_wide(SYSTEM_HOVER).as_ptr());
    SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
    manager.visible.clear();
    for (index, (key, binding)) in manager.config.bindings.iter().enumerate() {
        let (filter, target, remark) = describe(binding);
        if manager.filter != 0 && manager.filter != filter {
            continue;
        }
        let row = manager.visible.len();
        manager.visible.push(index);
        for (column, value) in [key.as_str(), &target, &remark].into_iter().enumerate() {
            let mut text = to_wide(value);
            let mut item: LVITEMW = mem::zeroed();
            item.mask = LVIF_TEXT;
            item.iItem = row as i32;
            item.iSubItem = column as i32;
            item.pszText = text.as_mut_ptr();
            if column == 0 {
                SendMessageW(list, LVM_INSERTITEMW, 0, &item as *const _ as LPARAM);
            } else {
                SendMessageW(list, LVM_SETITEMTEXTW, row, &item as *const _ as LPARAM);
            }
        }
        let mut item: LVITEMW = mem::zeroed();
        item.stateMask = LVIS_STATEIMAGEMASK;
        item.state = if binding.enabled { 2 << 12 } else { 1 << 12 };
        if selected == Some(index) || selected.is_none() && row == 0 {
            item.stateMask |= LVIS_SELECTED | LVIS_FOCUSED;
            item.state |= LVIS_SELECTED | LVIS_FOCUSED;
        }
        SendMessageW(list, LVM_SETITEMSTATE, row, &item as *const _ as LPARAM);
    }
    SendMessageW(list, WM_SETREDRAW, 1, 0);
    InvalidateRect(list, ptr::null(), 1);
    update_status(hwnd, manager);
}

unsafe fn selected(hwnd: HWND, manager: &Manager) -> Option<usize> {
    let row = SendMessageW(
        GetDlgItem(hwnd, LIST),
        LVM_GETNEXTITEM,
        usize::MAX,
        LVNI_SELECTED as LPARAM,
    );
    usize::try_from(row)
        .ok()
        .and_then(|index| manager.visible.get(index).copied())
}

unsafe fn update_status(hwnd: HWND, manager: &Manager) {
    let status = if let Some(index) = selected(hwnd, manager) {
        let (key, binding) = &manager.config.bindings[index];
        if !binding.enabled {
            format!("已停用热键  {key}")
        } else if hotkeys::is_registered(key) {
            format!("已启用热键  {key}")
        } else {
            format!("热键未注册  {key}")
        }
    } else {
        format!("共 {} 个热键", manager.visible.len())
    };
    set_ctrl_text(hwnd, STATUS, &status);
}

unsafe fn reload_if_changed(hwnd: HWND, manager: &mut Manager) -> bool {
    let config = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let current = &guard.as_ref()?.hotkey_cfg;
        (current != &manager.config).then(|| current.clone())
    });
    let Some(config) = config else { return false; };
    if GetDlgItem(hwnd, LIST) != 0 {
        let key = selected(hwnd, manager).map(|row| manager.config.bindings[row].0.clone());
        let row = key.and_then(|key| config.bindings.iter().position(|(name, _)| *name == key));
        manager.config = config;
        refresh(hwnd, manager, row);
    }
    true
}

unsafe fn save(hwnd: HWND, manager: &mut Manager, next: HotkeyConfig) -> bool {
    if reload_if_changed(hwnd, manager) {
        crate::advanced_runtime::message(hwnd, "热键配置已在其他窗口修改，请重新操作。");
        return false;
    }
    if let Err(error) = next.try_save(&manager.base) {
        crate::advanced_runtime::message(hwnd, &format!("保存热键失败：{error}"));
        return false;
    }
    manager.config = next.clone();
    APP_STATE.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            if let Some(app) = guard.as_mut() {
                app.hotkey_cfg = next;
            }
        }
    });
    hotkeys::sync(manager.main);
    true
}

unsafe fn edit(hwnd: HWND, manager: &mut Manager, index: Option<usize>, shortcut: Option<&str>) {
    let existing = index.and_then(|index| manager.config.bindings.get(index));
    let mut editor = Editor {
        base: manager.base.clone(),
        key: existing.map_or_else(String::new, |(key, _)| key.clone()),
        action: existing
            .map(|(_, binding)| binding.action.clone())
            .or_else(|| shortcut.map(|id| Action::Shortcut { id: id.into() })),
        remark: existing.map_or_else(String::new, |(_, binding)| binding.remark.clone()),
        enabled: existing.is_none_or(|(_, binding)| binding.enabled),
        initial_link: String::new(),
        initial_args: String::new(),
        initial_start: String::new(),
        selected_kind: None,
        path_mode: PathMode::Absolute,
        used_keys: manager
            .config
            .bindings
            .iter()
            .enumerate()
            .filter(|(row, _)| Some(*row) != index)
            .filter_map(|(_, (key, _))| Key::parse(key))
            .collect(),
    };
    if let Some(action) = &editor.action {
        match action {
            Action::Shortcut { id } => {
                if let Some((_, target, args, work_dir, _)) = shortcut_info(id) {
                    (
                        editor.initial_link,
                        editor.initial_args,
                        editor.initial_start,
                    ) = (target, args, work_dir);
                } else {
                    editor.initial_link = id.clone();
                }
            }
            Action::Target {
                target,
                args,
                work_dir,
                ..
            } => {
                (
                    editor.initial_link,
                    editor.initial_args,
                    editor.initial_start,
                ) = (target.clone(), args.clone(), work_dir.clone())
            }
            Action::Text { .. } => editor.initial_link = action.caption().into(),
        }
    }
    if editor.action.is_none() { editor.selected_kind=Some(TargetKind::File); }
    editor.path_mode=editor_kind(&editor,&editor.initial_link).path_mode(&editor.initial_link).unwrap_or_else(|| {
        if APP_STATE.with(|cell|cell.try_borrow().ok().is_some_and(|guard|guard.as_ref().is_some_and(|app|
            app.user_cfg.advanced.enabled(crate::advanced::Key::RelativePaths)))) { PathMode::Relative } else { PathMode::Absolute }
    });
    hotkeys::clear(manager.main);
    let result = show(hwnd, "设置热键", (442, 256), Dialog::Editor(editor));
    let Some(Dialog::Editor(editor)) = result else {
        hotkeys::sync(manager.main);
        return;
    };
    let Some(action) = editor.action else {
        hotkeys::sync(manager.main);
        return;
    };
    let mut next = manager.config.clone();
    let row = index.unwrap_or(next.bindings.len());
    let entry = (
        editor.key,
        Binding {
            enabled: editor.enabled,
            action,
            remark: editor.remark,
        },
    );
    if index.is_some() {
        next.bindings[row] = entry;
    } else {
        next.bindings.push(entry);
    }
    if save(hwnd, manager, next) {
        if GetDlgItem(hwnd, LIST) != 0 {
            refresh(hwnd, manager, Some(row));
        }
    } else {
        hotkeys::sync(manager.main);
    }
}

unsafe fn populate_editor(hwnd: HWND, editor: &Editor) {
    let key = field(hwnd, KEY, "热键", &editor.key, 23, 128);
    SetWindowSubclass(key, Some(capture_key), 1, 0);
    crate::edit_target_controls::populate_buttons(hwnd,font(),&[(TEXT,4)],398,21);
    label(hwnd,-1,"类型",15,59,40);
    crate::edit_target_controls::populate_buttons(hwnd,font(),&[(FILE,0),(FOLDER,1),(SYSTEM,2),(WEB,3)],55,53);
    button(hwnd,CONVERT,"",193,55,78);
    button(hwnd,PICK,"选文件…",282,55,84);
    field(hwnd, LINK, "链接", &editor.initial_link, 87, 369);
    field(hwnd, ARGS, "参数", &editor.initial_args, 119, 369);
    field(hwnd, START, "起始", &editor.initial_start, 151, 369);
    field(hwnd, REMARK, "备注", &editor.remark, 183, 369);
    button(hwnd, IDOK, "确定", 272, 222, 73);
    button(hwnd, IDCANCEL, "取消", 354, 222, 73);
    refresh_editor_types(hwnd,editor);
    SetFocus(key);
}

unsafe fn refresh_editor_types(hwnd:HWND,editor:&Editor) {
    let kind=editor_kind(editor,&get_ctrl_text(hwnd,LINK));
    let selected=if matches!(editor.action,Some(Action::Text { .. })) { TEXT } else {
        match kind { TargetKind::File=>FILE,TargetKind::Folder=>FOLDER,TargetKind::Web=>WEB,_=>SYSTEM }
    };
    SetPropW(hwnd,to_wide("KStartHotkeyType").as_ptr(),selected as isize);
    for id in [FILE,FOLDER,SYSTEM,WEB,TEXT] { InvalidateRect(GetDlgItem(hwnd,id),ptr::null(),0); }
    let file=matches!(kind,TargetKind::File|TargetKind::Folder) && selected!=TEXT;
    ShowWindow(GetDlgItem(hwnd,CONVERT),if file { SW_SHOW } else { SW_HIDE });
    ShowWindow(GetDlgItem(hwnd,PICK),if selected!=TEXT && kind!=TargetKind::Web { SW_SHOW } else { SW_HIDE });
    set_ctrl_text(hwnd,CONVERT,if editor.path_mode==PathMode::Relative { "相对路径" } else { "绝对路径" });
    set_ctrl_text(hwnd,PICK,match kind { TargetKind::Folder=>"选目录…",TargetKind::File=>"选文件…",_=>"选择功能…" });
}

unsafe extern "system" fn capture_key(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> isize {
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(capture_key), 1);
    }
    if matches!(message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_GETDLGCODE) {
        let (vk, queried) = if message == WM_GETDLGCODE {
            if lparam == 0 {
                return DefSubclassProc(hwnd, message, wparam, lparam);
            }
            let msg = &*(lparam as *const MSG);
            (msg.wParam as u16, msg.message)
        } else {
            (wparam as u16, message)
        };
        let mut modifier = 0;
        for (keys, bit) in [
            ([VK_CONTROL, VK_CONTROL], MOD_CONTROL),
            ([VK_MENU, VK_MENU], MOD_ALT),
            ([VK_SHIFT, VK_SHIFT], MOD_SHIFT),
            ([VK_LWIN, VK_RWIN], MOD_WIN),
        ] {
            if keys.into_iter().any(|key| GetKeyState(key as i32) < 0) {
                modifier |= bit;
            }
        }
        let name = (Key {
            modifiers: modifier,
            vk,
        })
        .name();
        let capture = name.is_some()
            && (modifier & !MOD_SHIFT != 0
                || !matches!(vk, VK_ESCAPE | VK_RETURN | VK_TAB | VK_BACK | VK_DELETE));
        if capture && matches!(queried, WM_KEYDOWN | WM_SYSKEYDOWN) {
            if message == WM_GETDLGCODE {
                return DLGC_WANTALLKEYS as isize;
            }
            SetWindowTextW(hwnd, to_wide(&name.unwrap_or_default()).as_ptr());
            return 0;
        }
    }
    if matches!(message, WM_CHAR | WM_SYSCHAR) {
        return 0;
    }
    if message == WM_KEYDOWN && matches!(wparam as u16, VK_BACK | VK_DELETE) {
        SetWindowTextW(hwnd, to_wide("").as_ptr());
        return 0;
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

unsafe fn set_target(hwnd: HWND, editor: &mut Editor, action: Action, args: &str, start: &str) {
    editor.initial_link = action.caption().into();
    editor.initial_args = args.into();
    editor.initial_start = start.into();
    set_ctrl_text(hwnd, LINK, &editor.initial_link);
    set_ctrl_text(hwnd, ARGS, args);
    set_ctrl_text(hwnd, START, start);
    if let Action::Target { kind, path_mode, .. } = &action {
        editor.selected_kind=Some(*kind);
        if let Some(mode)=path_mode { editor.path_mode=*mode; }
    }
    editor.action = Some(action);
    refresh_editor_types(hwnd,editor);
}

unsafe fn editor_command(hwnd: HWND, editor: &mut Editor, id: i32) {
    match id {
        PICK => {
            let kind=editor_kind(editor,&get_ctrl_text(hwnd,LINK));
            if !matches!(kind,TargetKind::File|TargetKind::Folder) {
                if let Some(choice)=choose_system(hwnd) {
                    set_target(hwnd,editor,Action::target(choice.kind,choice.target.into(),choice.args.into(),String::new()),choice.args,"");
                    if get_ctrl_text(hwnd,REMARK).is_empty() { set_ctrl_text(hwnd,REMARK,choice.label); }
                }
                return;
            }
            let id=if kind==TargetKind::Folder { FOLDER } else { FILE };
            let path = if id == FILE {
                crate::pick_file_dialog(hwnd, "添加文件", &[("所有文件", "*.*")])
            } else {
                crate::pick_folder_dialog(hwnd, "添加文件夹")
            };
            if let Some(path) = path {
                let kind = if id == FILE {
                    TargetKind::File
                } else {
                    TargetKind::Folder
                };
                let relative = editor.path_mode==PathMode::Relative;
                let to_display = |path: &std::path::Path| {
                    let expanded = path.to_string_lossy();
                    if relative {
                        targets::convert_path(&editor.base, &expanded, PathMode::Relative)
                            .unwrap_or_else(|| expanded.into_owned())
                    } else {
                        expanded.into_owned()
                    }
                };
                let start = if id == FILE {
                    path.parent().map(to_display).unwrap_or_default()
                } else {
                    String::new()
                };
                let args = get_ctrl_text(hwnd, ARGS);
                let action = Action::target(kind, to_display(&path), args.clone(), start.clone());
                set_target(hwnd, editor, action, &args, &start);
            }
        }
        FILE | FOLDER | SYSTEM | WEB => {
            let kind=match id { FOLDER=>TargetKind::Folder,SYSTEM=>TargetKind::System,WEB=>TargetKind::Web,_=>TargetKind::File };
            let args=get_ctrl_text(hwnd,ARGS);
            let start=get_ctrl_text(hwnd,START);
            set_target(hwnd,editor,Action::target(kind,get_ctrl_text(hwnd,LINK),args.clone(),start.clone()),&args,&start);
        }
        TEXT => {
            let existing = match &editor.action {
                Some(Action::Text { encrypted }) => match hotkeys::decrypt(encrypted) {
                    Some(value) => value,
                    None => {
                        crate::advanced_runtime::message(
                            hwnd,
                            "当前 Windows 账户无法读取原有文本。",
                        );
                        String::new()
                    }
                },
                _ => String::new(),
            };
            if let Some(Dialog::Text(value)) =
                show(hwnd, "热键输出文本", (362, 367), Dialog::Text(existing))
            {
                let Some(encrypted) = hotkeys::encrypt(&value) else {
                    crate::advanced_runtime::message(hwnd, "无法加密文本。");
                    return;
                };
                set_target(hwnd, editor, Action::Text { encrypted }, "", "");
            }
        }
        CONVERT => {
            let link = get_ctrl_text(hwnd, LINK);
            if link == editor.initial_link && matches!(&editor.action, Some(Action::Text { .. })) {
                return;
            }
            let kind = editor_kind(editor, &link);
            if !matches!(kind, TargetKind::File | TargetKind::Folder) {
                return;
            }
            let Some(mode)=crate::edit_target_controls::choose_path_mode(hwnd,GetDlgItem(hwnd,id),editor.path_mode) else { return; };
            let start = get_ctrl_text(hwnd, START);
            let converted = (if link.trim().is_empty() { Some(String::new()) } else { targets::convert_path(&editor.base, link.trim(), mode) }).zip(
                if start.trim().is_empty() {
                    Some(String::new())
                } else {
                    targets::convert_path(&editor.base, start.trim(), mode)
                },
            );
            if let Some((link, start)) = converted {
                editor.path_mode=mode;
                let args = get_ctrl_text(hwnd, ARGS);
                set_target(
                    hwnd,
                    editor,
                    Action::target(kind, link, args.clone(), start.clone()),
                    &args,
                    &start,
                );
            } else {
                crate::advanced_runtime::message(
                    hwnd,
                    "无法转换此路径。相对路径要求与 KStart 位于同一驱动器或共享位置。",
                );
            }
        }
        IDOK => {
            let key = get_ctrl_text(hwnd, KEY);
            let Some(key) = Key::parse(&key) else {
                crate::advanced_runtime::message(hwnd, "请按下有效的热键组合。");
                return;
            };
            if editor.used_keys.contains(&key) {
                crate::advanced_runtime::message(hwnd, "这个热键已经存在。");
                return;
            }
            let Some(key) = key.name() else {
                return;
            };
            let link = get_ctrl_text(hwnd, LINK);
            let args = get_ctrl_text(hwnd, ARGS);
            let start = get_ctrl_text(hwnd, START);
            if link.trim().is_empty() {
                crate::advanced_runtime::message(hwnd, "请输入链接或选择热键目标。");
                return;
            }
            let kind=editor_kind(editor,&link);
            let (link,start)=if matches!(kind,TargetKind::File|TargetKind::Folder)
                && !(link==editor.initial_link && matches!(editor.action,Some(Action::Text { .. }))) {
                let converted=targets::convert_path(&editor.base,link.trim(),editor.path_mode).zip(
                    if start.trim().is_empty() { Some(String::new()) } else { targets::convert_path(&editor.base,start.trim(),editor.path_mode) });
                let Some(paths)=converted else {
                    crate::advanced_runtime::message(hwnd,"无法转换路径，请检查目标和起始目录或选择绝对路径。");
                    return;
                };
                paths
            } else { (link,start) };
            let unchanged_text =
                link == editor.initial_link && matches!(&editor.action, Some(Action::Text { .. }));
            if !unchanged_text
                && (link != editor.initial_link
                    || args != editor.initial_args
                    || start != editor.initial_start
                    || editor.action.is_none())
            {
                let kind = editor_kind(editor, &link);
                editor.action = Some(Action::target(
                    kind,
                    link.trim().into(),
                    args,
                    start.trim().into(),
                ));
            }
            editor.key = key;
            editor.remark = get_ctrl_text(hwnd, REMARK);
            EndDialog(hwnd, IDOK as isize);
        }
        _ => {}
    }
}

fn editor_kind(editor: &Editor, path: &str) -> TargetKind {
    if let Some(kind)=editor.selected_kind { return kind; }
    if path == editor.initial_link {
        if let Some(Action::Target { kind, .. }) = &editor.action {
            return *kind;
        }
        if let Some(Action::Shortcut { id }) = &editor.action {
            if let Some((kind, ..)) = shortcut_info(id) {
                return kind;
            }
        }
    }
    TargetKind::infer(&editor.base, path.trim())
}

unsafe fn populate_text(hwnd: HWND, body: &str) {
    label(hwnd, -1, "以下文本将加密存储", 16, 26, 198);
    button(hwnd, CONTROLS, "添加控制字符", 233, 21, 111);
    let edit = create_ctrl(
        hwnd,
        font(),
        "EDIT",
        body,
        WS_EX_CLIENTEDGE,
        WS_TABSTOP
            | WS_VSCROLL
            | ES_MULTILINE as u32
            | ES_AUTOVSCROLL as u32
            | ES_WANTRETURN as u32,
        16,
        56,
        328,
        257,
        TEXT_BODY,
    );
    SendMessageW(edit, EM_SETLIMITTEXT, 8192, 0);
    button(hwnd, IDOK, "确定", 190, 332, 73);
    button(hwnd, IDCANCEL, "取消", 271, 332, 73);
    SetFocus(edit);
}

unsafe fn text_command(hwnd: HWND, body: &mut String, id: i32) {
    if id == CONTROLS {
        let choices: Vec<_> = hotkeys::CONTROLS
            .iter()
            .enumerate()
            .map(|(index, (label, ..))| (*label, index == 4))
            .collect();
        if let Some(index) = crate::popup::choose(hwnd, GetDlgItem(hwnd, id), &choices, 138) {
            let edit = GetDlgItem(hwnd, TEXT_BODY);
            let value = to_wide(&format!("{{{}}}", hotkeys::CONTROLS[index].1));
            SendMessageW(edit, EM_REPLACESEL, 1, value.as_ptr() as LPARAM);
            SetFocus(edit);
        }
    } else if id == IDOK {
        let value = get_ctrl_text(hwnd, TEXT_BODY);
        if value.is_empty() {
            crate::advanced_runtime::message(hwnd, "请输入要输出的文本。");
        } else {
            *body = value;
            EndDialog(hwnd, IDOK as isize);
        }
    }
}

#[derive(Clone, Copy)]
pub struct Choice {
    pub label: &'static str,
    pub target: &'static str,
    pub args: &'static str,
    pub kind: TargetKind,
}

const TABS: &[&str] = &[
    "系统链接",
    "系统操作",
    "音量控制",
    "控制面板",
    "拨号",
    "快速启动",
];
const SYSTEM_GROUPS: &[&[(&str, &str, &str)]] = &[
    &[
        ("我的电脑", "shell:MyComputerFolder", ""),
        ("我的文档", "shell:Personal", ""),
        ("控制面板", "control.exe", ""),
        ("回收站", "shell:RecycleBinFolder", ""),
        ("网上邻居", "shell:NetworkPlacesFolder", ""),
        ("资源管理器", "explorer.exe", ""),
        ("打印机", "shell:PrintersFolder", ""),
        ("注册表编辑器", "regedit.exe", ""),
        ("命令提示符", "cmd.exe", ""),
        ("文件夹选项", "control.exe", "folders"),
    ],
    &[
        ("关机", "kstart:shutdown", ""),
        ("重启", "kstart:restart", ""),
        ("注销", "kstart:logoff", ""),
        ("锁定计算机", "kstart:lock", ""),
        ("睡眠", "kstart:sleep", ""),
        ("休眠", "kstart:hibernate", ""),
        ("断开 Wi-Fi", "kstart:disconnect", ""),
        ("屏幕保护", "kstart:screensaver", ""),
        ("打开光驱", "kstart:cd-open", ""),
        ("关闭光驱", "kstart:cd-close", ""),
        ("关闭显示器", "kstart:display-off", ""),
        ("清空回收站", "kstart:recycle", ""),
    ],
    &[
        ("增大音量", "kstart:volume-up", ""),
        ("减小音量", "kstart:volume-down", ""),
        ("静音/取消静音", "kstart:volume-mute", ""),
        ("声音设置", "control.exe", "mmsys.cpl"),
    ],
    &[
        ("控制面板", "control.exe", ""),
        ("网络连接", "control.exe", "ncpa.cpl"),
        ("程序和功能", "control.exe", "appwiz.cpl"),
        ("日期和时间", "control.exe", "timedate.cpl"),
        ("鼠标", "control.exe", "main.cpl"),
        ("电源选项", "control.exe", "powercfg.cpl"),
    ],
    &[
        ("网络连接", "control.exe", "ncpa.cpl"),
        ("拨号连接", "rasphone.exe", ""),
    ],
    &[
        ("激活快速启动", "kstart:app-show", ""),
        ("隐藏快速启动", "kstart:app-hide", ""),
        ("激活/隐藏快速启动", "/AH/", ""),
        ("退出快速启动", "kstart:app-exit", ""),
        ("打开高级设置", "kstart:app-advanced", ""),
        ("打开热键管理", "kstart:app-hotkeys", ""),
        ("打开搜索窗口", "/Search/", ""),
    ],
];

pub unsafe fn choose_system(owner: HWND) -> Option<Choice> {
    match show(
        owner,
        "添加系统功能",
        (392, 426),
        Dialog::System {
            tab: 0,
            selected: None,
            destination: None,
        },
    ) {
        Some(Dialog::System { selected, .. }) => selected,
        _ => None,
    }
}

unsafe fn add_list_item(list: HWND, title: &str) {
    SendMessageW(list, LB_ADDSTRING, 0, to_wide(title).as_ptr() as LPARAM);
}

/// 快捷方式入口可连续单击添加；热键入口只选择一个目标。
pub unsafe fn add_system_shortcuts(owner: HWND, category: usize, group: usize) {
    show(owner, "添加系统功能", (392, 426), Dialog::System {
        tab: 0, selected: None, destination: Some((category, group)),
    });
}

unsafe fn populate_system(hwnd: HWND, multiple: bool) {
    let tab = create_ctrl(hwnd, font(), "SysTabControl32", "", 0, WS_TABSTOP,
        14, 14, 364, 26, TAB);
    for (index, title) in TABS.iter().enumerate() {
        let mut text = to_wide(title);
        let mut item: TCITEMW = mem::zeroed();
        item.mask = TCIF_TEXT;
        item.pszText = text.as_mut_ptr();
        SendMessageW(tab, TCM_INSERTITEMW, index, &item as *const _ as LPARAM);
    }
    // 页签只占顶部，不与白色列表重叠，避免缩放时页签背景盖住列表。
    let list = create_ctrl(hwnd, font(), "SysListView32", "", WS_EX_CLIENTEDGE,
        WS_TABSTOP | WS_CLIPSIBLINGS | LVS_SMALLICON | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
        14, 42, 364, 316, SYSTEM_LIST);
    SendMessageW(list, LVM_SETBKCOLOR, 0, 0x00ffffff);
    SendMessageW(list, LVM_SETTEXTBKCOLOR, 0, 0x00ffffff);
    SendMessageW(list, LVM_SETEXTENDEDLISTVIEWSTYLE, 0, LVS_EX_DOUBLEBUFFER as LPARAM);
    SetWindowSubclass(list, Some(system_list_key), 1, 0);
    if multiple {
        create_ctrl(hwnd, font(), "BUTTON", "允许一次添加多个(&M)", 0,
            WS_TABSTOP | BS_AUTOCHECKBOX as u32, 14, 386, 240, 24, SYSTEM_REPEAT);
    }
    button(hwnd, IDCANCEL, "关闭", 304, 386, 73);
    refresh_system(hwnd, 0);
}

const SYSTEM_HOVER: &str = "KStart.SystemHover";

unsafe fn system_hit(list: HWND, point: windows_sys::Win32::Foundation::POINT) -> isize {
    let mut hit: LVHITTESTINFO = mem::zeroed();
    hit.pt = point;
    SendMessageW(list, LVM_HITTEST, 0, &mut hit as *mut _ as LPARAM)
}

/// 边框包含图标矩形外侧像素，重绘时必须擦除背景，不能只刷新原图标。
unsafe fn clear_system_hover(list: HWND) {
    if list == 0 { return; }
    RemovePropW(list,to_wide(SYSTEM_HOVER).as_ptr());
    InvalidateRect(list,ptr::null(),1);
}

/// 使用自绘后置阶段只描图标边框，不改变单击直接添加行为。
unsafe fn draw_system_hover(draw: &NMLVCUSTOMDRAW) -> isize {
    if draw.nmcd.dwDrawStage == CDDS_PREPAINT { return CDRF_NOTIFYPOSTPAINT as isize; }
    if draw.nmcd.dwDrawStage == CDDS_POSTPAINT {
        let list = draw.nmcd.hdr.hwndFrom;
        let row = GetPropW(list, to_wide(SYSTEM_HOVER).as_ptr()) - 1;
        if row >= 0 && GetForegroundWindow() == GetAncestor(list,GA_ROOT) {
            let mut rect: RECT = mem::zeroed();
            rect.left = LVIR_ICON as i32;
            if SendMessageW(list,LVM_GETITEMRECT,row as usize,&mut rect as *mut _ as LPARAM) != 0 {
                rect.left-=2;rect.top-=2;rect.right+=2;rect.bottom+=2;
                FrameRect(draw.nmcd.hdc,&rect,GetSysColorBrush(COLOR_HIGHLIGHT));
            }
        }
    }
    CDRF_DODEFAULT as isize
}

unsafe extern "system" fn system_list_key(
    hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize,
) -> isize {
    if message == WM_MOUSEMOVE {
        let row = system_hit(hwnd, windows_sys::Win32::Foundation::POINT {
            x:lparam as i16 as i32, y:(lparam>>16) as i16 as i32 });
        let previous = GetPropW(hwnd,to_wide(SYSTEM_HOVER).as_ptr()) - 1;
        if row != previous {
            SetPropW(hwnd,to_wide(SYSTEM_HOVER).as_ptr(),row+1);
            InvalidateRect(hwnd,ptr::null(),1);
        }
        let mut tracking = TRACKMOUSEEVENT { cbSize:mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags:TME_LEAVE, hwndTrack:hwnd, dwHoverTime:0 };
        TrackMouseEvent(&mut tracking);
    }
    if matches!(message,WM_MOUSELEAVE | WM_KILLFOCUS)
        || message == WM_SHOWWINDOW && wparam == 0
        || message == WM_ENABLE && wparam == 0 {
        clear_system_hover(hwnd);
    }
    if message == WM_SETCURSOR && lparam as u16 as u32 == HTCLIENT {
        let mut point = mem::zeroed(); GetCursorPos(&mut point); ScreenToClient(hwnd,&mut point);
        SetCursor(LoadCursorW(0,if system_hit(hwnd,point)>=0 {IDC_HAND}else{IDC_ARROW}));
        return 1;
    }
    let enter = wparam as u16 == VK_RETURN;
    if message == WM_GETDLGCODE && enter { return DLGC_WANTALLKEYS as isize; }
    if message == WM_KEYDOWN && enter {
        PostMessageW(GetParent(hwnd), WM_COMMAND, IDOK as usize, 0);
        return 0;
    }
    if message == WM_NCDESTROY {
        RemovePropW(hwnd,to_wide(SYSTEM_HOVER).as_ptr());
        let images = SendMessageW(hwnd, LVM_GETIMAGELIST, LVSIL_SMALL as usize, 0);
        SendMessageW(hwnd, LVM_SETIMAGELIST, LVSIL_SMALL as usize, 0);
        if images != 0 { ImageList_Destroy(images); }
        RemoveWindowSubclass(hwnd, Some(system_list_key), 1);
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

unsafe fn refresh_system(hwnd: HWND, tab: usize) {
    let base = APP_STATE.with(|cell| cell.try_borrow().ok()
        .and_then(|guard| guard.as_ref().map(|app| app.base_dir.clone()))).unwrap_or_default();
    let list = GetDlgItem(hwnd, SYSTEM_LIST);
    RemovePropW(list,to_wide(SYSTEM_HOVER).as_ptr());
    SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
    let images = ImageList_Create(16, 16, ILC_COLOR32 | ILC_MASK, 16, 4);
    let old = SendMessageW(list, LVM_SETIMAGELIST, LVSIL_SMALL as usize, images);
    if old != 0 { ImageList_Destroy(old); }
    for (index, &(title, target, args)) in SYSTEM_GROUPS[tab].iter().enumerate() {
        let path = crate::system_icons::path(&base, target, args);
        let icon = LoadImageW(0, to_wide(&path.to_string_lossy()).as_ptr(), IMAGE_ICON,
            16, 16, LR_LOADFROMFILE);
        let image = if icon != 0 {
            let image = ImageList_ReplaceIcon(images, -1, icon);
            DestroyIcon(icon);
            image
        } else {
            ImageList_ReplaceIcon(images, -1, LoadIconW(0, IDI_APPLICATION))
        };
        let mut text = to_wide(title);
        let mut item: LVITEMW = mem::zeroed();
        item.mask = LVIF_TEXT | LVIF_IMAGE;
        item.iItem = index as i32;
        item.pszText = text.as_mut_ptr();
        item.iImage = image;
        SendMessageW(list, LVM_INSERTITEMW, 0, &item as *const _ as LPARAM);
    }
    layout_system_list(hwnd);
}

const SYSTEM_CELL_WIDTH: i32 = 150;
const SYSTEM_ROW_HEIGHT: i32 = 24;

fn system_item_position(index: usize, width: i32) -> (i32, i32) {
    let columns = ((width - 4) / SYSTEM_CELL_WIDTH).max(1) as usize;
    (2 + (index % columns) as i32 * SYSTEM_CELL_WIDTH,
        2 + (index / columns) as i32 * SYSTEM_ROW_HEIGHT)
}

/// 专用锚点布局，保持页签、边距和按钮大小，列表占据新增空间。
pub unsafe fn layout_system_dialog(hwnd: HWND) -> bool {
    let list = GetDlgItem(hwnd, SYSTEM_LIST);
    if list == 0 { return false; }
    let mut rect: RECT = mem::zeroed(); GetClientRect(hwnd,&mut rect);
    let (w,h) = (rect.right,rect.bottom);
    for (id,x,y,width,height) in [
        (TAB,14,14,w-28,26),
        (SYSTEM_LIST,14,42,w-28,h-110),
        (SYSTEM_REPEAT,14,h-40,(w-114).min(240),24),
        (IDCANCEL,w-88,h-40,73,24),
    ] {
        let control=GetDlgItem(hwnd,id);
        if control != 0 {
            SetWindowPos(control,0,x,y,width.max(1),height.max(1),SWP_NOZORDER|SWP_NOACTIVATE);
        }
    }
    clear_system_hover(list);
    layout_system_list(hwnd);
    RedrawWindow(list,ptr::null(),0,RDW_INVALIDATE|RDW_ERASE|RDW_UPDATENOW);
    true
}

/// 150 像素固定列距，窗口能容纳几列就显示几列，逐行排列。
pub unsafe fn layout_system_list(hwnd: HWND) {
    let list = GetDlgItem(hwnd, SYSTEM_LIST);
    if list == 0 { return; }
    let count = SendMessageW(list, LVM_GETITEMCOUNT, 0, 0).max(0) as usize;
    // 换行可能使原生垂直滚动条出现，按最终客户区宽度再复核一次。
    for _ in 0..2 {
        let mut rect: RECT = mem::zeroed(); GetClientRect(list,&mut rect);
        for index in 0..count {
            let (x,y) = system_item_position(index,rect.right);
            SendMessageW(list,LVM_SETITEMPOSITION,index,(x | (y << 16)) as LPARAM);
        }
        let mut current: RECT = mem::zeroed(); GetClientRect(list,&mut current);
        if current.right == rect.right { break; }
    }
    InvalidateRect(list,ptr::null(),1);
}

unsafe fn choose_system_row(hwnd: HWND, tab: usize) -> Option<Choice> {
    let row = SendMessageW(GetDlgItem(hwnd, SYSTEM_LIST), LVM_GETNEXTITEM,
        usize::MAX, LVNI_SELECTED as LPARAM);
    let &(label, target, args) = SYSTEM_GROUPS[tab].get(usize::try_from(row).ok()?)?;
    Some(Choice { label, target, args,
        kind: if tab == 5 { TargetKind::Launcher } else { TargetKind::System } })
}

/// 单击或回车直接添加，是否保留窗口由连续添加选项决定。
unsafe fn activate_system(hwnd: HWND, state: &RefCell<(Dialog, (i32, i32))>) {
    let Ok(mut guard) = state.try_borrow_mut() else { return; };
    let Dialog::System { tab, selected, destination } = &mut guard.0 else { return; };
    let Some(choice) = choose_system_row(hwnd, *tab) else { return; };
    *selected = Some(choice);
    let destination = *destination;
    let repeat = SendMessageW(GetDlgItem(hwnd, SYSTEM_REPEAT), BM_GETCHECK, 0, 0) != 0;
    drop(guard);
    if let Some((category, group)) = destination {
        if !crate::add_system_shortcut(category, group, choice) { return; }
    }
    if destination.is_none() || !repeat { EndDialog(hwnd, IDOK as isize); }
}

fn icons() -> &'static [Option<RgbaSurface>; 4] {
    static SURFACES: OnceLock<[Option<RgbaSurface>; 4]> = OnceLock::new();
    SURFACES.get_or_init(|| {
        ICONS.map(|(_, bytes, _)| {
            let image = image::load_from_memory(bytes).ok()?.to_rgba8();
            Some(RgbaSurface::from_pixels(image.width(), image.height(), image.pixels().map(|p| p.0).collect()))
        })
    })
}

unsafe fn draw_item(draw: &DRAWITEMSTRUCT) -> bool {
    let id = draw.CtlID as i32;
    if let Some(index)=[FILE,FOLDER,SYSTEM,WEB,TEXT].iter().position(|&value|value==id) {
        let selected=GetPropW(GetParent(draw.hwndItem),to_wide("KStartHotkeyType").as_ptr())==id as isize;
        crate::edit_target_controls::draw_type(draw,index,selected);
        return true;
    }
    if id != FILTER {
        return false;
    }
    let button = (FILE..=TEXT).contains(&id);
    let selected = draw.itemState & ODS_SELECTED != 0;
    let color = if selected {
        COLOR_HIGHLIGHT
    } else if button {
        COLOR_BTNFACE
    } else {
        COLOR_WINDOW
    };
    FillRect(draw.hDC, &draw.rcItem, GetSysColorBrush(color));
    let [r, g, b, _] = GetSysColor(color).to_le_bytes();
    let rect = draw.rcItem;
    let icon = if button {
        (id - FILE) as usize
    } else if id == FILTER {
        1
    } else {
        2
    };
    if let Some(surface) = &icons()[icon] {
        let x = if button {
            rect.left + (rect.right - rect.left - 16) / 2
        } else {
            rect.left + 4
        };
        blit_surface_on_bg(draw.hDC, surface, x, rect.top + 4, 16, 16, [r, g, b]);
    }
    if !button && draw.itemID != u32::MAX {
        let mut name = [0u16; 80];
        let len = SendMessageW(
            draw.hwndItem,
            LB_GETTEXT,
            draw.itemID as usize,
            name.as_mut_ptr() as LPARAM,
        );
        if (1..80).contains(&len) {
            let mut area = RECT {
                left: rect.left + 24,
                ..rect
            };
            let old_font = SelectObject(draw.hDC, font() as _);
            let old_mode = SetBkMode(draw.hDC, TRANSPARENT as i32);
            let old_color = SetTextColor(
                draw.hDC,
                GetSysColor(if selected {
                    COLOR_HIGHLIGHTTEXT
                } else {
                    COLOR_WINDOWTEXT
                }),
            );
            DrawTextW(
                draw.hDC,
                name.as_mut_ptr(),
                len as i32,
                &mut area,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SetTextColor(draw.hDC, old_color);
            SetBkMode(draw.hDC, old_mode);
            SelectObject(draw.hDC, old_font);
        }
    }
    if draw.itemState & ODS_FOCUS != 0 {
        DrawFocusRect(draw.hDC, &rect);
    }
    true
}

unsafe extern "system" fn dialog_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> isize {
    #[cfg(test)]
    if message == WM_TIMER && crate::dialog_tests::step(hwnd, wparam) { return 1; }
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, lparam);
    }
    if message == WM_DRAWITEM {
        return (lparam as *const DRAWITEMSTRUCT)
            .as_ref()
            .is_some_and(|draw| draw_item(draw)) as isize;
    }
    let manager = MANAGER_WINDOW.with_borrow(|window| {
        window.as_ref().filter(|(handle, _)| *handle == hwnd).map(|(_, state)| Rc::clone(state))
    });
    if message == WM_NCDESTROY && manager.is_some() {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        MANAGER_WINDOW.with_borrow_mut(|window| *window = None);
        return 0;
    }
    if message == WM_CLOSE || message == WM_COMMAND && wparam as u16 as i32 == IDCANCEL {
        if let Some(state) = manager {
            if IsWindowEnabled(hwnd) != 0 && state.try_borrow().is_ok() {
                crate::dialog_lifecycle::destroy(hwnd);
            }
        } else {
            EndDialog(hwnd, IDCANCEL as isize);
        }
        return 1;
    }
    if message == WM_ACTIVATE && wparam as u16 as u32 == WA_INACTIVE {
        clear_system_hover(GetDlgItem(hwnd,SYSTEM_LIST));
    }
    if !matches!(message, WM_INITDIALOG | WM_COMMAND | WM_NOTIFY | WM_ACTIVATE) {
        return 0;
    }
    let Some(state) =
        (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<(Dialog, (i32, i32))>).as_ref()
    else {
        return 0;
    };
    if message == WM_COMMAND && wparam as u16 as i32 == IDOK {
        let system = state.try_borrow().ok().is_some_and(|state| matches!(state.0, Dialog::System { .. }));
        if system {
            activate_system(hwnd, state);
            return 1;
        }
    }
    if message == WM_NOTIFY {
        if let Some(header) = (lparam as *const NMHDR).as_ref() {
            if header.idFrom == SYSTEM_LIST as usize && header.code == NM_CUSTOMDRAW {
                let result = draw_system_hover(&*(lparam as *const NMLVCUSTOMDRAW));
                SetWindowLongPtrW(hwnd,DWLP_MSGRESULT as i32,result);
                return 1;
            }
            if header.idFrom == SYSTEM_LIST as usize && header.code == NM_CLICK {
                if (*(lparam as *const NMITEMACTIVATE)).iItem >= 0 {
                    activate_system(hwnd, state);
                }
                return 1;
            }
        }
    }
    let Ok(mut state) = state.try_borrow_mut() else {
        return 0;
    };
    let (dialog, size) = &mut *state;
    if message == WM_ACTIVATE {
        if wparam as u16 as u32 != WA_INACTIVE {
            if let Dialog::Manager(manager) = dialog {
                reload_if_changed(hwnd, manager);
            }
        }
        return 0;
    }
    if message == WM_INITDIALOG {
        center(hwnd, *size);
        let result = match dialog {
            Dialog::Manager(manager) => {
                populate_manager(hwnd, manager);
                1
            }
            Dialog::Editor(editor) => {
                populate_editor(hwnd, editor);
                0
            }
            Dialog::Text(body) => {
                populate_text(hwnd, body);
                0
            }
            Dialog::System { destination, .. } => {
                populate_system(hwnd, destination.is_some());
                1
            }
        };
        drop(state);
        crate::dialog_layout::install(hwnd, false);
        #[cfg(test)]
        crate::dialog_tests::arm(hwnd);
        return result;
    }
    let id = wparam as u16 as i32;
    let notification = (wparam >> 16) as u16 as u32;
    if message == WM_COMMAND {
        match dialog {
            Dialog::Manager(manager) => match id {
                ADD => edit(hwnd, manager, None, None),
                MODIFY => {
                    if let Some(row) = selected(hwnd, manager) {
                        edit(hwnd, manager, Some(row), None);
                    }
                }
                DELETE => {
                    if let Some(row) = selected(hwnd, manager) {
                        let mut next = manager.config.clone();
                        next.bindings.remove(row);
                        if save(hwnd, manager, next) {
                            refresh(hwnd, manager, None);
                        }
                    }
                }
                FILTER if notification == LBN_SELCHANGE => {
                    let index = SendMessageW(GetDlgItem(hwnd, FILTER), LB_GETCURSEL, 0, 0);
                    manager.filter = index.max(0) as usize;
                    refresh(hwnd, manager, None);
                }
                _ => {}
            },
            Dialog::Editor(editor) => editor_command(hwnd, editor, id),
            Dialog::Text(body) => text_command(hwnd, body, id),
            Dialog::System { .. } => {}
        }
        return 1;
    }
    let Some(header) = (lparam as *const NMHDR).as_ref() else {
        return 0;
    };
    match dialog {
        Dialog::Manager(manager) if header.idFrom == LIST as usize => {
            if header.code == NM_DBLCLK {
                if let Some(row) = selected(hwnd, manager) {
                    edit(hwnd, manager, Some(row), None);
                }
            } else if header.code == LVN_ITEMCHANGED {
                let changed = &*(lparam as *const NMLISTVIEW);
                let from = changed.uOldState & LVIS_STATEIMAGEMASK;
                let to = changed.uNewState & LVIS_STATEIMAGEMASK;
                if changed.uChanged & LVIF_STATE != 0 && from != 0 && to != 0 && from != to {
                    if let Some(&row) = manager.visible.get(changed.iItem as usize) {
                        let mut next = manager.config.clone();
                        next.bindings[row].1.enabled = to == 2 << 12;
                        if !save(hwnd, manager, next) {
                            refresh(hwnd, manager, Some(row));
                        }
                    }
                }
                update_status(hwnd, manager);
            }
        }
        Dialog::System { tab, .. }
            if header.idFrom == TAB as usize && header.code == TCN_SELCHANGE =>
        {
            *tab = SendMessageW(GetDlgItem(hwnd, TAB), TCM_GETCURSEL, 0, 0)
                .clamp(0, (TABS.len() - 1) as isize) as usize;
            refresh_system(hwnd, *tab);
        }
        _ => {}
    }
    0
}

#[cfg(test)]
mod system_icon_tests {
    use super::*;

    #[test]
    fn system_grid_reflows_at_fixed_150_pixel_boundaries() {
        assert_eq!(system_item_position(1,303),(2,26));
        assert_eq!(system_item_position(1,304),(152,2));
        assert_eq!(system_item_position(2,453),(2,26));
        assert_eq!(system_item_position(2,454),(302,2));
        assert_eq!(system_item_position(3,454),(2,26));
        assert_eq!(system_item_position(3,604),(452,2));
        assert_eq!(system_item_position(9,604),(152,50));
    }

    #[test]
    fn every_system_choice_has_a_decodable_icon_that_reloads_from_saved_path() {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut store = crate::model::AppDataStore::default_store();
        for group in SYSTEM_GROUPS {
            for &(label, target, args) in *group {
                let relative = crate::system_icons::relative_path(target, args);
                let icon = RgbaSurface::load_file(&base.join(relative))
                    .unwrap_or_else(|| panic!("{label} 的图标无法读取：{relative}"));
                assert!(icon.pixels().iter().any(|pixel| pixel[3] > 0), "{label} 图标全透明");
                store.shortcuts[0].icon_key = relative.into();
                let tree = store.build_runtime_tree(base, &Default::default(), &Default::default());
                let item = tree.iter().flat_map(|cat| &cat.groups).flat_map(|group| &group.items)
                    .find(|item| item.id == store.shortcuts[0].id).unwrap();
                assert!(item.custom_icon_16.is_some(), "{label} 保存的图标路径无法重新加载");
            }
        }
    }
}

#[cfg(test)]
mod editor_ui_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool,Ordering};
    static MENU_OK:AtomicBool=AtomicBool::new(false);
    unsafe extern "system" fn check_menu(hwnd:HWND,_:u32,id:usize,_:u32) {
        KillTimer(hwnd,id);
        let window=crate::dialog_tests::menu_window();
        if window!=0 {
            let menu=SendMessageW(window,0x01e1,0,0);
            MENU_OK.store(GetMenuItemCount(menu)==2
                && GetMenuState(menu,1,MF_BYPOSITION)&MF_CHECKED!=0
                && GetMenuState(menu,0,MF_BYPOSITION)&MF_CHECKED==0,Ordering::Relaxed);
        }
        EndMenu();
    }
    #[test]
    fn editor_types_and_path_menu_when_requested() {
        let Some(base)=std::env::var_os("KSTART_HOTKEY_EDITOR_UI_BASE") else { return; };
        let base=PathBuf::from(base);
        unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX { dwSize:mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC:ICC_LISTVIEW_CLASSES|ICC_TAB_CLASSES });
            crate::dialog_tests::enable(true);
            for modifying in [false,true] {
                let editor=Editor { base:base.clone(),key:"Ctrl+F10".into(),
                    action:modifying.then(||Action::target(TargetKind::File,"D:\\example.exe".into(),String::new(),String::new())),
                    remark:String::new(),enabled:true,initial_link:if modifying { "D:\\example.exe".into() } else { String::new() },
                    initial_args:String::new(),initial_start:String::new(),used_keys:vec![],
                    selected_kind:Some(TargetKind::File),path_mode:PathMode::Absolute };
                let shot=base.join(if modifying { "hotkey-modify-types.png" } else { "hotkey-add-types.png" });
                crate::dialog_tests::queue(move |hwnd| {
                    for id in [FILE,FOLDER,SYSTEM,WEB,TEXT] { assert_ne!(GetDlgItem(hwnd,id),0); }
                    assert_eq!(get_ctrl_text(hwnd,CONVERT),"绝对路径");
                    assert_ne!(IsWindowVisible(GetDlgItem(hwnd,CONVERT)),0);
                    crate::dialog_tests::capture(hwnd,&shot);
                    MENU_OK.store(false,Ordering::Relaxed);
                    SetTimer(hwnd,99,100,Some(check_menu));
                    SendMessageW(hwnd,WM_COMMAND,CONVERT as usize,0);
                    assert!(MENU_OK.load(Ordering::Relaxed),"菜单应有两行并勾选绝对路径");
                    for (id,has_path) in [(WEB,false),(SYSTEM,false),(FOLDER,true),(FILE,true)] {
                        SendMessageW(hwnd,WM_COMMAND,id as usize,0);
                        assert_eq!(GetPropW(hwnd,to_wide("KStartHotkeyType").as_ptr()),id as isize);
                        assert_eq!(IsWindowVisible(GetDlgItem(hwnd,CONVERT))!=0,has_path);
                    }
                    crate::dialog_tests::assert_paint_settles(hwnd,"hotkey-type-editor");
                    PostMessageW(hwnd,WM_COMMAND,IDCANCEL as usize,0);
                });
                assert!(show(0,"热键编辑验证",(442,256),Dialog::Editor(editor)).is_none());
            }
            crate::dialog_tests::enable(false);
        }
    }
}
