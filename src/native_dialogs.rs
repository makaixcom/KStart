//! Windows 原生控件管理弹窗模块
//! 将【修改快捷方式】【热键管理】【类别管理】【栏目排序】【皮肤管理器】五大管理弹窗
//! 从纯软件自绘迁移为 Windows 原生标准控件（LISTBOX / EDIT / BUTTON / SysTabControl32），
//! 天然支持键盘上下键切换、原生滚动条、Tab 焦点流转及系统中文输入法 (IME)。

use crate::model::{CategoryTab, ShortcutItem};
use crate::renderer::{ActiveModal, EditShortcutDialogState};
use crate::skin_assets::RgbaSurface;
use crate::{to_wide, AppState};
use std::ptr;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Gdi::{
    InvalidateRect, SetBkMode, SetDIBitsToDevice,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HFONT,
    TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    TCIF_TEXT, TCITEMW, TCM_GETCURSEL, TCM_INSERTITEMW, WC_TABCONTROLW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CBS_DROPDOWNLIST, CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL,
    CreateWindowExW, GetDlgItem, GetWindowTextLengthW, GetWindowTextW, SendMessageW,
    SetWindowTextW, ShowWindow, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON,
    BS_AUTORADIOBUTTON, BS_OWNERDRAW, BS_PUSHBUTTON, ES_AUTOHSCROLL, ES_AUTOVSCROLL, ES_MULTILINE,
    ES_WANTRETURN, IDCANCEL, IDOK, LBS_NOINTEGRALHEIGHT, LBS_NOTIFY, LB_ADDSTRING, LB_GETCURSEL,
    LB_RESETCONTENT, LB_SETCURSEL, SW_HIDE, SW_SHOW, WM_SETFONT, WS_CHILD,
    WS_EX_CLIENTEDGE, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

// ==========================================
// 原生子控件 ID 常量定义
// ==========================================
pub const ID_SKIN_LIST: i32 = 1001;
pub const ID_SKIN_AUTHOR_EDIT: i32 = 1002;
pub const ID_SKIN_APPLY: i32 = 1003;

pub const ID_CAT_BTN_NEW: i32 = 1101;
pub const ID_CAT_BTN_DEL: i32 = 1102;
pub const ID_CAT_BTN_RENAME: i32 = 1103;
pub const ID_CAT_BTN_ENC: i32 = 1104;
pub const ID_CAT_BTN_UP: i32 = 1105;
pub const ID_CAT_BTN_DOWN: i32 = 1106;
pub const ID_CAT_LIST: i32 = 1107;
pub const ID_CAT_BTN_ICON: i32 = 1110;
pub const ID_CAT_ADD_ICON: i32 = 1111;
pub const ID_CAT_MANAGE_ICONS: i32 = 1112;

pub const ID_COL_LIST: i32 = 1201;
pub const ID_COL_BTN_UP: i32 = 1202;
pub const ID_COL_BTN_DOWN: i32 = 1203;


pub const ID_EDIT_TAB: i32 = 1400;
pub const ID_EDIT_LBL_TITLE: i32 = 1401;
pub const ID_EDIT_TITLE: i32 = 1402;
pub const ID_EDIT_LBL_LINK: i32 = 1403;
pub const ID_EDIT_PICK_FILE: i32 = 1404;
pub const ID_EDIT_PICK_DIR: i32 = 1405;
pub const ID_EDIT_PATH: i32 = 1406;
pub const ID_EDIT_LBL_ICON: i32 = 1407;
pub const ID_EDIT_ICON: i32 = 1408;
pub const ID_EDIT_PICK_ICON: i32 = 1409;
pub const ID_EDIT_ICON_PREVIEW: i32 = 1499;
pub const ID_EDIT_LBL_COLOR: i32 = 1410;
pub const ID_EDIT_LBL_ARGS: i32 = 1411;
pub const ID_EDIT_ARGS: i32 = 1412;
pub const ID_EDIT_LBL_DIR: i32 = 1413;
pub const ID_EDIT_DIR: i32 = 1414;
pub const ID_EDIT_LBL_HK: i32 = 1415;
pub const ID_EDIT_HK: i32 = 1416;
pub const ID_EDIT_CHK_MIN: i32 = 1417;
pub const ID_EDIT_REMARK: i32 = 1418;
pub const ID_EDIT_LBL_KIND: i32 = 1419;
pub const ID_EDIT_KIND: i32 = 1420;
pub const ID_EDIT_LBL_PATH_MODE: i32 = 1421;
pub const ID_EDIT_PATH_MODE: i32 = 1422;
pub const ID_EDIT_COLOR_BASE: i32 = 1450; // 统一文字颜色选择器

/// 弹窗客户区基础宽高 `(width, height)` 与标题
pub fn native_modal_client_info(modal: &ActiveModal) -> (i32, i32, &'static str) {
    match modal {
        ActiveModal::Advanced(_) => (crate::advanced_dialog::WIDTH, crate::advanced_dialog::HEIGHT, "高级设置"),
        ActiveModal::RecentSettings => (375, 180, "设置最近使用按钮"),
        ActiveModal::About => (522, 405, "关于快速启动"),
        ActiveModal::SkinManager => (600, 500, "皮肤管理器"),
        ActiveModal::CategoryManager { .. } => (410, 438, "类别管理"),
        ActiveModal::ColumnSort { .. } => (350, 320, "栏目排序"),
        ActiveModal::Search(_) => (crate::search_dialog::WIDTH, crate::search_dialog::HEIGHT, "搜索"),
        ActiveModal::EditShortcut(ed) => {
            if ed.is_new && !ed.recent_button {
                (380, 432, "新建快捷方式")
            } else {
                (380, 432, "修改快捷方式")
            }
        }
        _ => (0, 0, ""),
    }
}

/// 创建原生子控件并统一样式字体
pub(crate) unsafe fn create_ctrl(
    parent: HWND,
    hfont: HFONT,
    cls: &str,
    text: &str,
    ex_style: u32,
    style: u32,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    id: i32,
) -> HWND {
    create_classic_ctrl(parent, hfont, cls, text, ex_style, style, x, y, w, h, id)
}

/// 经典对话框保留系统原生按钮，与旧版管理界面的布局和交互一致。
pub(crate) unsafe fn create_classic_ctrl(
    parent: HWND, hfont: HFONT, cls: &str, text: &str, ex_style: u32, style: u32,
    x: i32, y: i32, w: i32, h: i32, id: i32,
) -> HWND {
    let hinstance = GetModuleHandleW(ptr::null());
    let w_cls = to_wide(cls);
    let w_txt = to_wide(text);
    let ctrl = CreateWindowExW(
        ex_style,
        w_cls.as_ptr(),
        w_txt.as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        x,
        y,
        w,
        h,
        parent,
        id as isize,
        hinstance,
        ptr::null(),
    );
    if ctrl != 0 && hfont != 0 {
        SendMessageW(ctrl, WM_SETFONT, hfont as usize, 1);
    }
    if ctrl != 0 && cls.eq_ignore_ascii_case("EDIT") {
        windows_sys::Win32::UI::Shell::SetWindowSubclass(ctrl, Some(edit_proc), 0x4b5345, 0);
    }
    // 说明框由 EDIT 自身管理滚动条，避免独立窄条覆盖原生非客户区。
    if ![ID_SKIN_LIST, ID_SKIN_AUTHOR_EDIT, ID_EDIT_REMARK, crate::about_dialog::INTRO, crate::update::TEXT].contains(&id)
        && ["EDIT", "LISTBOX", "SysListView32"].iter().any(|class| cls.eq_ignore_ascii_case(class)) {
        crate::dialog_scrollbars::install(ctrl);
    }
    if ctrl != 0 && cls.eq_ignore_ascii_case("COMBOBOX") {
        use windows_sys::Win32::UI::Controls::{COMBOBOXINFO, GetComboBoxInfo};
        let mut info: COMBOBOXINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
        if GetComboBoxInfo(ctrl, &mut info) != 0 {
            crate::dialog_scrollbars::install(info.hwndList);
        }
    }
    ctrl
}

/// 补充标准 EDIT 的全选快捷键，其余编辑、撤销、剪贴板和输入法均由系统处理。
unsafe extern "system" fn edit_proc(
    hwnd: HWND, message: u32, wp: usize, lp: isize, id: usize, _: usize,
) -> isize {
    use windows_sys::Win32::UI::{
        Controls::EM_SETSEL,
        Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_MENU},
        Shell::{DefSubclassProc, RemoveWindowSubclass},
        WindowsAndMessaging::{
            GetDlgCtrlID, WM_CHAR, WM_CLEAR, WM_CUT, WM_KEYDOWN, WM_KEYUP, WM_NCDESTROY,
            WM_PASTE, WM_SETTEXT, WM_SIZE, WM_UNDO,
        },
    };
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(edit_proc), id);
    }
    if message == WM_KEYDOWN && wp == b'A' as usize
        && GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(VK_MENU as i32) >= 0
    {
        SendMessageW(hwnd, EM_SETSEL, 0, -1);
        return 0;
    }
    if message == WM_CHAR && wp == 1 {
        SendMessageW(hwnd, EM_SETSEL, 0, -1);
        return 0;
    }
    let result = DefSubclassProc(hwnd, message, wp, lp);
    if GetDlgCtrlID(hwnd) == ID_EDIT_REMARK
        && matches!(
            message,
            WM_SIZE | WM_SETTEXT | WM_CHAR | WM_KEYDOWN | WM_KEYUP | WM_PASTE | WM_CUT | WM_CLEAR | WM_UNDO
        )
    {
        sync_remark_scrollbar(hwnd);
    }
    result
}

/// 快捷方式备注框仅在文本行数超出可见区域时显示原生垂直滚动条，避免短内容出现灰色禁用条。
unsafe fn sync_remark_scrollbar(hwnd: HWND) {
    use windows_sys::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{GetDC, GetTextMetricsW, ReleaseDC, SelectObject, TEXTMETRICW},
        UI::{
            Controls::{EM_GETLINECOUNT, EM_GETRECT, ShowScrollBar},
            WindowsAndMessaging::{GetClientRect, GetWindowLongW, GWL_STYLE, SB_VERT, WM_GETFONT},
        },
    };
    let mut area: RECT = std::mem::zeroed();
    if SendMessageW(hwnd, EM_GETRECT, 0, &mut area as *mut RECT as isize) == 0 {
        GetClientRect(hwnd, &mut area);
    }
    let dc = GetDC(hwnd);
    if dc == 0 {
        return;
    }
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
    let old = if font != 0 { SelectObject(dc, font) } else { 0 };
    let mut metrics: TEXTMETRICW = std::mem::zeroed();
    let measured = GetTextMetricsW(dc, &mut metrics) != 0;
    if old != 0 {
        SelectObject(dc, old);
    }
    ReleaseDC(hwnd, dc);
    if !measured {
        return;
    }
    let lines = SendMessageW(hwnd, EM_GETLINECOUNT, 0, 0) as i32;
    let needed = lines * metrics.tmHeight.max(1) > (area.bottom - area.top);
    let visible = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VSCROLL != 0;
    if visible != needed {
        ShowScrollBar(hwnd, SB_VERT as i32, needed as i32);
    }
}

/// 读取控件文本
pub unsafe fn get_ctrl_text(parent: HWND, id: i32) -> String {
    let h = GetDlgItem(parent, id);
    if h == 0 {
        return String::new();
    }
    let len = GetWindowTextLengthW(h);
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0u16; (len + 1) as usize];
    let copied = GetWindowTextW(h, buf.as_mut_ptr(), len + 1);
    String::from_utf16_lossy(&buf[..copied.max(0) as usize])
}

/// 设置控件文本
pub unsafe fn set_ctrl_text(parent: HWND, id: i32, text: &str) {
    let h = GetDlgItem(parent, id);
    if h != 0 {
        let w = to_wide(text);
        SetWindowTextW(h, w.as_ptr());
    }
}

/// 向 ListBox 追加条目
unsafe fn listbox_add(lb: HWND, text: &str) {
    let w = to_wide(text);
    SendMessageW(lb, LB_ADDSTRING, 0, w.as_ptr() as isize);
}

/// 在原生窗口上创建对应弹窗的全部子控件
pub unsafe fn populate_native_dialog(hwnd: HWND, hfont: HFONT, app: &AppState) {
    match &app.modal {
        ActiveModal::About => crate::about_dialog::populate(hwnd, hfont),
        ActiveModal::SkinManager => { crate::skin_manager::populate(hwnd, hfont, app); }

        ActiveModal::CategoryManager { selected_idx, .. } => {
            crate::category_dialog::populate(hwnd, hfont, app, *selected_idx);
        }

        ActiveModal::ColumnSort { selected_idx, .. } => {
            create_ctrl(
                hwnd,
                hfont,
                "STATIC",
                "请选择栏目并使用【上移】/【下移】调整栏目顺序：",
                0,
                0,
                12,
                12,
                326,
                18,
                -1,
            );
            let lb = create_ctrl(
                hwnd,
                hfont,
                "LISTBOX",
                "",
                WS_EX_CLIENTEDGE,
                WS_VSCROLL | WS_TABSTOP | (LBS_NOTIFY as u32) | (LBS_NOINTEGRALHEIGHT as u32),
                12,
                36,
                326,
                232,
                ID_COL_LIST,
            );
            if let Some(cat) = app.categories.get(app.active_category) {
                refresh_column_listbox(lb, cat, *selected_idx);
            }
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "上移(&U)",
                0,
                WS_TABSTOP | (BS_PUSHBUTTON as u32),
                12,
                280,
                76,
                26,
                ID_COL_BTN_UP,
            );
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "下移(&D)",
                0,
                WS_TABSTOP | (BS_PUSHBUTTON as u32),
                96,
                280,
                76,
                26,
                ID_COL_BTN_DOWN,
            );
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "关闭",
                0,
                WS_TABSTOP | (BS_DEFPUSHBUTTON as u32),
                262,
                280,
                76,
                26,
                IDCANCEL,
            );
            SetFocus(lb);
        }

        ActiveModal::RecentSettings => {
            create_ctrl(hwnd,hfont,"BUTTON","自定义的快捷方式",0,BS_AUTORADIOBUTTON as u32,25,20,240,24,1900);
            SendMessageW(GetDlgItem(hwnd,1900),BM_SETCHECK,1,0);
            create_ctrl(hwnd,hfont,"BUTTON","修改(&S)",0,WS_TABSTOP,45,52,80,26,1901);
            let check = create_ctrl(hwnd,hfont,"BUTTON","锁定最近使用（保留当前快捷方式）",0,WS_TABSTOP | BS_AUTOCHECKBOX as u32,25,92,320,24,1902);
            SendMessageW(check,BM_SETCHECK,app.user_cfg.recent_locked as usize,0);
            create_ctrl(hwnd,hfont,"BUTTON","确定",0,WS_TABSTOP | BS_DEFPUSHBUTTON as u32,195,140,76,26,IDOK);
            create_ctrl(hwnd,hfont,"BUTTON","取消",0,WS_TABSTOP,279,140,76,26,IDCANCEL);
        }
        ActiveModal::EditShortcut(ed) => {
            let w_tab_cls = String::from_utf16_lossy(
                std::slice::from_raw_parts(WC_TABCONTROLW, 15),
            );
            let tab = create_ctrl(
                hwnd,
                hfont,
                &w_tab_cls,
                "",
                0,
                WS_TABSTOP,
                10,
                10,
                360,
                372,
                ID_EDIT_TAB,
            );
            let mut w_t0 = to_wide("常规");
            let mut item0 = TCITEMW {
                mask: TCIF_TEXT,
                dwState: 0,
                dwStateMask: 0,
                pszText: w_t0.as_mut_ptr(),
                cchTextMax: 0,
                iImage: 0,
                lParam: 0,
            };
            SendMessageW(tab, TCM_INSERTITEMW, 0, &mut item0 as *mut _ as isize);

            let mut w_t1 = to_wide("备注");
            let mut item1 = TCITEMW {
                mask: TCIF_TEXT,
                dwState: 0,
                dwStateMask: 0,
                pszText: w_t1.as_mut_ptr(),
                cchTextMax: 0,
                iImage: 0,
                lParam: 0,
            };
            SendMessageW(tab, TCM_INSERTITEMW, 1, &mut item1 as *mut _ as isize);

            // 【常规】页签控件
            create_ctrl(hwnd, hfont, "STATIC", "", 0,
                0x000D, // SS_OWNERDRAW：由父窗口处理 WM_DRAWITEM。
                26, 44, 36, 36, ID_EDIT_ICON_PREVIEW);
            create_ctrl(hwnd, hfont, "STATIC", "标题:", 0, 0, 68, 52, 42, 18, ID_EDIT_LBL_TITLE);
            let ed_title = create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.title,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                114,
                49,
                242,
                22,
                ID_EDIT_TITLE,
            );

            create_ctrl(hwnd, hfont, "STATIC", "类型:", 0, 0, 22, 86, 42, 18, ID_EDIT_LBL_KIND);
            create_ctrl(hwnd, hfont, "COMBOBOX", "", 0,
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 68, 82, 206, 160, ID_EDIT_KIND);
            create_ctrl(hwnd, hfont, "STATIC", "路径:", 0, 0, 22, 118, 42, 18, ID_EDIT_LBL_PATH_MODE);
            create_ctrl(hwnd, hfont, "COMBOBOX", "", 0,
                WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32, 68, 114, 288, 100, ID_EDIT_PATH_MODE);
            create_ctrl(hwnd, hfont, "STATIC", "链接:", 0, 0, 22, 147, 42, 18, ID_EDIT_LBL_LINK);
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "选文件...",
                0,
                WS_TABSTOP | (BS_PUSHBUTTON as u32),
                282,
                82,
                74,
                24,
                ID_EDIT_PICK_FILE,
            );
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "选目录...",
                0,
                WS_TABSTOP | (BS_PUSHBUTTON as u32),
                282,
                82,
                74,
                24,
                ID_EDIT_PICK_DIR,
            );
            create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.target_path,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                68,
                144,
                288,
                22,
                ID_EDIT_PATH,
            );

            init_edit_target_choices(hwnd, app, ed);
            crate::edit_target_controls::populate(hwnd, hfont);

            create_ctrl(hwnd, hfont, "STATIC", "图标:", 0, 0, 22, 180, 42, 18, ID_EDIT_LBL_ICON);
            create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.icon_key,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                68,
                177,
                248,
                22,
                ID_EDIT_ICON,
            );
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "",
                0,
                WS_TABSTOP | BS_OWNERDRAW as u32,
                324,
                172,
                32,
                32,
                ID_EDIT_PICK_ICON,
            );

            create_ctrl(hwnd, hfont, "STATIC", "颜色:", 0, 0, 22, 216, 42, 18, ID_EDIT_LBL_COLOR);
            let color=if ed.use_default_color {String::new()} else {crate::model::format_hex_color(ed.text_color)};
            create_ctrl(hwnd,hfont,"BUTTON",&color,0,WS_TABSTOP|BS_OWNERDRAW as u32,
                68,213,288,22,ID_EDIT_COLOR_BASE);

            create_ctrl(hwnd, hfont, "STATIC", "参数:", 0, 0, 22, 250, 42, 18, ID_EDIT_LBL_ARGS);
            create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.args,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                68,
                247,
                288,
                22,
                ID_EDIT_ARGS,
            );

            create_ctrl(hwnd, hfont, "STATIC", "起始:", 0, 0, 22, 282, 42, 18, ID_EDIT_LBL_DIR);
            create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.work_dir,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                68,
                279,
                288,
                22,
                ID_EDIT_DIR,
            );

            create_ctrl(hwnd, hfont, "STATIC", "热键:", 0, 0, 22, 314, 42, 18, ID_EDIT_LBL_HK);
            create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.hotkey,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_AUTOHSCROLL as u32),
                68,
                311,
                288,
                22,
                ID_EDIT_HK,
            );

            let chk = create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "运行后最小化快速启动",
                0,
                WS_TABSTOP | (BS_AUTOCHECKBOX as u32),
                68,
                344,
                200,
                20,
                ID_EDIT_CHK_MIN,
            );
            SendMessageW(chk, BM_SETCHECK, if ed.minimize_on_run { 1 } else { 0 }, 0);

            // 【备注】页签控件
            let ed_remark = create_ctrl(
                hwnd,
                hfont,
                "EDIT",
                &ed.remark,
                WS_EX_CLIENTEDGE,
                WS_TABSTOP | (ES_MULTILINE as u32) | (ES_AUTOVSCROLL as u32) | WS_VSCROLL | (ES_WANTRETURN as u32),
                24,
                46,
                332,
                320,
                ID_EDIT_REMARK,
            );
            sync_remark_scrollbar(ed_remark);

            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "确定",
                0,
                WS_TABSTOP | (BS_DEFPUSHBUTTON as u32),
                206,
                394,
                78,
                26,
                IDOK,
            );
            create_ctrl(
                hwnd,
                hfont,
                "BUTTON",
                "取消",
                0,
                WS_TABSTOP | (BS_PUSHBUTTON as u32),
                292,
                394,
                78,
                26,
                IDCANCEL,
            );
            switch_edit_tab_visibility(hwnd, ed.active_tab);
            SetFocus(ed_title);
        }

        _ => {}
    }
}

pub unsafe fn refresh_category_listbox(lb: HWND, categories: &[CategoryTab], sel: usize) {
    if lb == 0 {
        return;
    }
    SendMessageW(lb, LB_RESETCONTENT, 0, 0);
    for cat in categories {
        let suffix = if cat.encrypted { " [已加密]" } else { "" };
        listbox_add(lb, &format!("{}{}", cat.name, suffix));
    }
    if !categories.is_empty() {
        SendMessageW(lb, LB_SETCURSEL, sel.min(categories.len() - 1), 0);
    }
}

pub unsafe fn refresh_column_listbox(lb: HWND, cat: &CategoryTab, sel: usize) {
    if lb == 0 {
        return;
    }
    SendMessageW(lb, LB_RESETCONTENT, 0, 0);
    for (idx, grp) in cat.groups.iter().enumerate() {
        listbox_add(lb, &format!("({}) -= {} =-", idx + 1, grp.title));
    }
    if !cat.groups.is_empty() {
        SendMessageW(lb, LB_SETCURSEL, sel.min(cat.groups.len() - 1), 0);
    }
}

/// 类型与路径方式由用户选择；初始化后不再用链接推断覆盖用户选择。
unsafe fn init_edit_target_choices(hwnd: HWND, app: &AppState, ed: &EditShortcutDialogState) {
    let kind = ed.target_kind_hint.unwrap_or_else(|| {
        if ed.target_path.is_empty() { crate::targets::TargetKind::File }
        else { crate::targets::TargetKind::infer(&app.base_dir, &ed.target_path) }
    });
    for label in ["文件", "文件夹", "系统功能", "网址"] {
        SendMessageW(GetDlgItem(hwnd, ID_EDIT_KIND), CB_ADDSTRING, 0, to_wide(label).as_ptr() as isize);
    }
    if kind == crate::targets::TargetKind::Launcher {
        SendMessageW(GetDlgItem(hwnd, ID_EDIT_KIND), CB_ADDSTRING, 0, to_wide("启动器功能").as_ptr() as isize);
    }
    for label in ["绝对路径", "相对路径"] {
        SendMessageW(GetDlgItem(hwnd, ID_EDIT_PATH_MODE), CB_ADDSTRING, 0, to_wide(label).as_ptr() as isize);
    }
    let relative = if ed.is_new {
        app.user_cfg.advanced.enabled(crate::advanced::Key::RelativePaths)
    } else {
        kind.path_mode(&ed.target_path) == Some(crate::targets::PathMode::Relative)
    };
    SendMessageW(GetDlgItem(hwnd, ID_EDIT_PATH_MODE), CB_SETCURSEL, relative as usize, 0);
    let index = match kind {
        crate::targets::TargetKind::File => 0, crate::targets::TargetKind::Folder => 1,
        crate::targets::TargetKind::System => 2, crate::targets::TargetKind::Web => 3,
        crate::targets::TargetKind::Launcher => 4,
    };
    SendMessageW(GetDlgItem(hwnd, ID_EDIT_KIND), CB_SETCURSEL, index, 0);
}

pub unsafe fn edit_target_kind(hwnd: HWND) -> crate::targets::TargetKind {
    use crate::targets::TargetKind;
    match SendMessageW(GetDlgItem(hwnd, ID_EDIT_KIND), CB_GETCURSEL, 0, 0) {
        1 => TargetKind::Folder,
        2 => TargetKind::System,
        3 => TargetKind::Web,
        4 => TargetKind::Launcher,
        _ => TargetKind::File,
    }
}

pub unsafe fn select_edit_target_kind(hwnd: HWND, kind: crate::targets::TargetKind) {
    use crate::targets::TargetKind;
    let index = match kind {
        TargetKind::File => 0, TargetKind::Folder => 1, TargetKind::System => 2,
        TargetKind::Web => 3, TargetKind::Launcher => 4,
    };
    SendMessageW(GetDlgItem(hwnd, ID_EDIT_KIND), CB_SETCURSEL, index, 0);
    update_edit_target_controls(hwnd);
}

/// 系统功能、网址和启动器功能不使用文件路径方式。
pub unsafe fn update_edit_target_controls(hwnd: HWND) {
    let enabled = matches!(edit_target_kind(hwnd), crate::targets::TargetKind::File | crate::targets::TargetKind::Folder);
    for id in [ID_EDIT_LBL_PATH_MODE, ID_EDIT_PATH_MODE] {
        windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(GetDlgItem(hwnd, id), enabled as i32);
    }
    let general = tab_get_cursel(hwnd, ID_EDIT_TAB) == 0;
    crate::edit_target_controls::refresh(hwnd, general);
    for (id, kind) in [(ID_EDIT_PICK_FILE, crate::targets::TargetKind::File),
        (ID_EDIT_PICK_DIR, crate::targets::TargetKind::Folder)] {
        ShowWindow(GetDlgItem(hwnd, id), if general && edit_target_kind(hwnd) == kind { SW_SHOW } else { SW_HIDE });
    }
}

/// 路径和起始目录一起转换；转换失败时保留原文，不提交数据。
pub unsafe fn normalize_edit_paths(hwnd: HWND, base: &std::path::Path) -> bool {
    use crate::targets::{self, PathMode, TargetKind};
    if !matches!(edit_target_kind(hwnd), TargetKind::File | TargetKind::Folder) { return true; }
    let path = get_ctrl_text(hwnd, ID_EDIT_PATH);
    let start = get_ctrl_text(hwnd, ID_EDIT_DIR);
    let mode = if SendMessageW(GetDlgItem(hwnd, ID_EDIT_PATH_MODE), CB_GETCURSEL, 0, 0) == 1 {
        PathMode::Relative
    } else { PathMode::Absolute };
    let convert = |value: &str| {
        if value.trim().is_empty() { Some(String::new()) }
        else { targets::convert_path(base, value.trim(), mode) }
    };
    if let Some((path, start)) = convert(&path).zip(convert(&start)) {
        set_ctrl_text(hwnd, ID_EDIT_PATH, &path);
        set_ctrl_text(hwnd, ID_EDIT_DIR, &start);
        true
    } else {
        let relative = TargetKind::File.path_mode(&path) == Some(PathMode::Relative);
        SendMessageW(GetDlgItem(hwnd, ID_EDIT_PATH_MODE), CB_SETCURSEL, relative as usize, 0);
        crate::advanced_runtime::message(hwnd, "无法转换路径。相对路径要求目标和起始目录与 KStart 数据根目录位于同一驱动器，请检查路径或选择绝对路径。");
        false
    }
}

pub unsafe fn switch_edit_tab_visibility(hwnd: HWND, active_tab: usize) {
    let show_gen = if active_tab == 0 { SW_SHOW } else { SW_HIDE };
    let show_rem = if active_tab == 1 { SW_SHOW } else { SW_HIDE };
    for id in [
        ID_EDIT_ICON_PREVIEW,
        ID_EDIT_LBL_TITLE,
        ID_EDIT_TITLE,
        ID_EDIT_LBL_KIND,
        ID_EDIT_KIND,
        ID_EDIT_LBL_PATH_MODE,
        ID_EDIT_PATH_MODE,
        ID_EDIT_LBL_LINK,
        ID_EDIT_PICK_FILE,
        ID_EDIT_PICK_DIR,
        ID_EDIT_PATH,
        ID_EDIT_LBL_ICON,
        ID_EDIT_ICON,
        ID_EDIT_PICK_ICON,
        ID_EDIT_LBL_COLOR,
        ID_EDIT_LBL_ARGS,
        ID_EDIT_ARGS,
        ID_EDIT_LBL_DIR,
        ID_EDIT_DIR,
        ID_EDIT_LBL_HK,
        ID_EDIT_HK,
        ID_EDIT_CHK_MIN,
    ] {
        let h = GetDlgItem(hwnd, id);
        if h != 0 {
            ShowWindow(h, show_gen);
        }
    }
    for idx in 0..8 {
        let h = GetDlgItem(hwnd, ID_EDIT_COLOR_BASE + idx);
        if h != 0 {
            ShowWindow(h, show_gen);
        }
    }
    let h_rem = GetDlgItem(hwnd, ID_EDIT_REMARK);
    if h_rem != 0 {
        ShowWindow(h_rem, show_rem);
        if active_tab == 1 {
            sync_remark_scrollbar(h_rem);
        }
    }
    crate::edit_target_controls::refresh(hwnd, active_tab == 0);
    InvalidateRect(hwnd, ptr::null(), 1);
}

/// 仅在图标内容改变后刷新预览，不从父窗口 WM_PAINT 中触发。
pub unsafe fn refresh_edit_icons(hwnd: HWND) {
    for id in [ID_EDIT_ICON_PREVIEW, ID_EDIT_PICK_ICON] {
        let control = GetDlgItem(hwnd, id);
        if control != 0 { InvalidateRect(control, ptr::null(), 1); }
    }
}

/// 将 `RgbaSurface` 合成至指定背景并直接用 GDI 绘制到 HDC
pub(crate) unsafe fn blit_surface_on_bg(
    hdc: HDC,
    surf: &RgbaSurface,
    dst_x: i32,
    dst_y: i32,
    dst_w: i32,
    dst_h: i32,
    bg_rgb: [u8; 3],
) {
    if surf.width == 0 || surf.height == 0 || dst_w <= 0 || dst_h <= 0 {
        return;
    }
    // 可选图片缺失时的透明表面直接跳过，不能用背景色覆盖已有画面。
    if surf.pixels().iter().all(|pixel| pixel[3] == 0) {
        return;
    }
    // SetDIBitsToDevice 只复制像素，不会缩放；先匹配目标尺寸，避免小图标被裁切。
    let scaled = surf.resize_to(dst_w as u32, dst_h as u32);
    let surf = &scaled;
    let mut bgra = Vec::with_capacity((surf.width * surf.height) as usize);
    for p in surf.pixels() {
        let a = p[3] as u32;
        let inv = 255 - a;
        let r = ((p[0] as u32 * a + bg_rgb[0] as u32 * inv) / 255) as u32;
        let g = ((p[1] as u32 * a + bg_rgb[1] as u32 * inv) / 255) as u32;
        let b = ((p[2] as u32 * a + bg_rgb[2] as u32 * inv) / 255) as u32;
        bgra.push(b | (g << 8) | (r << 16) | 0xFF00_0000);
    }
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: surf.width as i32,
            biHeight: -(surf.height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [std::mem::zeroed()],
    };
    SetDIBitsToDevice(
        hdc,
        dst_x,
        dst_y,
        dst_w.min(surf.width as i32) as u32,
        dst_h.min(surf.height as i32) as u32,
        0,
        0,
        0,
        surf.height,
        bgra.as_ptr() as *const core::ffi::c_void,
        &bmi,
        DIB_RGB_COLORS,
    );
}

/// 绘制原生弹窗中的图像预览与色块（如皮肤缩略图、分类图标、快捷方式图标及 8 色调色板）
pub unsafe fn paint_native_modal_extras(hwnd: HWND, hdc: HDC, app: &AppState) {
    SetBkMode(hdc, TRANSPARENT as i32);

    match &app.modal {
        ActiveModal::SkinManager => { crate::skin_manager::paint_splitter(hwnd, hdc); }
        ActiveModal::CategoryManager { .. } => {}
        ActiveModal::EditShortcut(_) => {}
        _ => {}
    }
}

/// 从原生 Edit 控件同步【修改/新建快捷方式】内容并提交保存
pub unsafe fn commit_edit_shortcut_from_controls(
    hwnd: HWND,
    app: &mut AppState,
    ed_state: EditShortcutDialogState,
) {
    let title = get_ctrl_text(hwnd, ID_EDIT_TITLE);
    let target_path = get_ctrl_text(hwnd, ID_EDIT_PATH);
    let icon_key = get_ctrl_text(hwnd, ID_EDIT_ICON);
    let args = get_ctrl_text(hwnd, ID_EDIT_ARGS);
    let work_dir = get_ctrl_text(hwnd, ID_EDIT_DIR);
    let hotkey = get_ctrl_text(hwnd, ID_EDIT_HK);
    let remark = get_ctrl_text(hwnd, ID_EDIT_REMARK);
    let min_chk = SendMessageW(GetDlgItem(hwnd, ID_EDIT_CHK_MIN), BM_GETCHECK, 0, 0) != 0;
    let target_kind = edit_target_kind(hwnd);
    if app.user_cfg.advanced.enabled(crate::advanced::Key::WebIcons)
        && crate::advanced_web_icon::is_web_url(&target_path) && ed_state.pending_icon_16.is_none() {
        crate::advanced_web_icon::fetch_for_shortcut(target_path.clone());
    }

    if ed_state.recent_button {
        app.user_cfg.recent_item = Some(ShortcutItem {
            column_added_at: 0, id: "recent_button".into(), category_id: String::new(), column_id: String::new(),
            name: title, target_path, target_kind, icon_key,
            custom_icon_16: ed_state.pending_icon_16.clone(), text_color: ed_state.text_color,
            use_default_color: ed_state.use_default_color, args, work_dir, remark, minimize_on_run: min_chk,
        });
        app.hotkey_cfg.set_hotkey_for_shortcut("recent_button", &hotkey);
        app.hotkey_cfg.save(&app.base_dir);
        crate::hotkeys::changed(app.main_hwnd);
        app.user_cfg.save(&app.base_dir);
        InvalidateRect(app.main_hwnd, ptr::null(), 0);
        return;
    }

    let mut updated_item_id = ed_state.shortcut_id.clone();

    if ed_state.is_new {
        let _ = app.ensure_column(ed_state.cat_idx, ed_state.grp_idx);
        if let Some(cat) = app.categories.get_mut(ed_state.cat_idx) {
            let grp_idx = ed_state.grp_idx.min(cat.groups.len().saturating_sub(1));
            if let Some(grp) = cat.groups.get_mut(grp_idx) {
                let final_title = if title.trim().is_empty() {
                    "新建快捷方式".to_string()
                } else {
                    title.trim().to_string()
                };
                let custom_icon_16 = ed_state.pending_icon_16.clone();
                let final_icon_key = icon_key.trim().to_string();
                grp.items.push(ShortcutItem { column_added_at: crate::model::next_column_added_at(), use_default_color: ed_state.use_default_color,
                    id: updated_item_id.clone(),
                    category_id: cat.id.clone(),
                    column_id: grp.id.clone(),
                    name: final_title,
                    target_path,
                    target_kind,
                    icon_key: final_icon_key,
                    custom_icon_16,
                    text_color: ed_state.text_color,
                    args,
                    work_dir,
                    remark,
                    minimize_on_run: min_chk,
                });
            }
        }
    } else if let Some(cat) = app.categories.get_mut(ed_state.cat_idx) {
        if let Some(grp) = cat.groups.get_mut(ed_state.grp_idx) {
            if let Some(item) = grp.items.get_mut(ed_state.item_idx) {
                updated_item_id = item.id.clone();
                item.name = title;
                item.target_kind = target_kind;
                item.target_path = target_path;
                item.icon_key = icon_key;
                if let Some(ref ico) = ed_state.pending_icon_16 {
                    item.custom_icon_16 = Some(ico.clone());
                }
                item.text_color = ed_state.text_color;
                item.use_default_color = ed_state.use_default_color;
                item.args = args;
                item.work_dir = work_dir;
                item.remark = remark;
                item.minimize_on_run = min_chk;
            }
        }
    }

    app.hotkey_cfg.set_hotkey_for_shortcut(&updated_item_id, &hotkey);
    app.hotkey_cfg.save(&app.base_dir);
    crate::hotkeys::changed(app.main_hwnd);
    app.persist_data();
}

/// 读取当前 ListBox 选中索引
pub unsafe fn listbox_get_cursel(hwnd: HWND, id: i32) -> Option<usize> {
    let lb = GetDlgItem(hwnd, id);
    if lb == 0 {
        return None;
    }
    let sel = SendMessageW(lb, LB_GETCURSEL, 0, 0) as isize;
    if sel >= 0 {
        Some(sel as usize)
    } else {
        None
    }
}

/// 读取 `TabControl` 当前选中页签索引
pub unsafe fn tab_get_cursel(hwnd: HWND, id: i32) -> usize {
    let tab = GetDlgItem(hwnd, id);
    if tab == 0 {
        return 0;
    }
    let sel = SendMessageW(tab, TCM_GETCURSEL, 0, 0) as isize;
    if sel >= 0 {
        sel as usize
    } else {
        0
    }
}
