//! 快捷方式编辑窗口的类型图标与路径模式按钮。
use crate::{native_dialogs::*, to_wide};
use std::{mem, ptr, sync::OnceLock};
use windows_sys::Win32::{Foundation::HWND, Graphics::Gdi::*,
    UI::{Controls::*, WindowsAndMessaging::*}};
const FIRST: i32 = 1460;
const PATH: i32 = 1464;

pub unsafe fn populate(owner: HWND, font: HFONT) {
    populate_buttons(owner, font, &[(FIRST,0),(FIRST+1,1),(FIRST+2,2),(FIRST+3,3)],68,80);
    create_ctrl(owner, font, "BUTTON", "", 0, WS_TABSTOP | BS_PUSHBUTTON as u32,
        206, 82, 72, 24, PATH);
}

/// 共用类型图标按钮与悬停说明。
pub unsafe fn populate_buttons(owner: HWND, font: HFONT, buttons: &[(i32,usize)], x:i32, y:i32) {
    static LABELS: OnceLock<[Vec<u16>; 5]> = OnceLock::new();
    let labels = LABELS.get_or_init(|| ["文件", "目录", "系统功能", "网页", "输出文本"].map(to_wide));
    let tip = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW, to_wide("tooltips_class32").as_ptr(),
        ptr::null(), WS_POPUP | TTS_ALWAYSTIP | TTS_NOPREFIX, 0,0,0,0, owner,0,0,ptr::null());
    for (offset, &(id, index)) in buttons.iter().enumerate() {
        let label = &labels[index];
        let button = create_ctrl(owner, font, "BUTTON", &String::from_utf16_lossy(&label[..label.len()-1]),
            0, WS_TABSTOP | BS_OWNERDRAW as u32, x + offset as i32 * 34, y, 30, 28, id);
        if tip != 0 {
            let mut tool: TTTOOLINFOW = mem::zeroed();
            tool.cbSize = mem::size_of::<TTTOOLINFOW>() as u32;
            tool.uFlags = TTF_IDISHWND | TTF_SUBCLASS;
            tool.hwnd = owner; tool.uId = button as usize; tool.lpszText = label.as_ptr().cast_mut();
            if SendMessageW(tip, TTM_ADDTOOLW, 0, &tool as *const _ as isize) == 0 {
                tool.cbSize = mem::offset_of!(TTTOOLINFOW, lpReserved) as u32;
                SendMessageW(tip, TTM_ADDTOOLW, 0, &tool as *const _ as isize);
            }
        }
    }
}

pub unsafe fn refresh(owner: HWND, general: bool) {
    // 旧下拉框保留选择值，兼容原有路径转换与编辑提交逻辑。
    for id in [ID_EDIT_KIND, ID_EDIT_PATH_MODE, ID_EDIT_LBL_PATH_MODE] {
        ShowWindow(GetDlgItem(owner,id), SW_HIDE);
    }
    for id in FIRST..PATH {
        let button=GetDlgItem(owner,id);
        ShowWindow(button, if general { SW_SHOW } else { SW_HIDE });
        InvalidateRect(button, ptr::null(), 0);
    }
    let file = matches!(edit_target_kind(owner), crate::targets::TargetKind::File | crate::targets::TargetKind::Folder);
    ShowWindow(GetDlgItem(owner,PATH), if general && file { SW_SHOW } else { SW_HIDE });
    let relative=SendMessageW(GetDlgItem(owner,ID_EDIT_PATH_MODE),CB_GETCURSEL,0,0)==1;
    set_ctrl_text(owner,PATH,if relative { "相对路径" } else { "绝对路径" });
}

pub unsafe fn command(owner: HWND, id: i32) -> bool {
    if id == FIRST + 3 {
        let context = crate::APP_STATE.with(|cell| {
            let guard = cell.try_borrow().ok()?;
            let app = guard.as_ref()?;
            let crate::renderer::ActiveModal::EditShortcut(editor) = &app.modal else { return None; };
            Some((app.base_dir.clone(), editor.pending_icon_16.clone()))
        });
        let Some((base, icon)) = context else { return true; };
        let initial = (edit_target_kind(owner) == crate::targets::TargetKind::Web).then(|| crate::web_link_dialog::Draft {
            url: get_ctrl_text(owner, ID_EDIT_PATH), name: get_ctrl_text(owner, ID_EDIT_TITLE),
            icon, icon_source: get_ctrl_text(owner, ID_EDIT_ICON),
        });
        let Some(draft) = crate::web_link_dialog::show_with_initial(owner, base, initial) else { return true; };
        select_edit_target_kind(owner, crate::targets::TargetKind::Web);
        for (id, value) in [(ID_EDIT_TITLE, draft.name.as_str()), (ID_EDIT_PATH, draft.url.as_str()),
            (ID_EDIT_ICON, draft.icon_source.as_str()), (ID_EDIT_ARGS, ""), (ID_EDIT_DIR, "")] {
            set_ctrl_text(owner, id, value);
        }
        crate::APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(app) = guard.as_mut() {
                    if let crate::renderer::ActiveModal::EditShortcut(editor) = &mut app.modal {
                        editor.target_kind_hint = Some(crate::targets::TargetKind::Web);
                        editor.pending_icon_16 = draft.icon;
                    }
                }
            }
        });
        refresh_edit_icons(owner);
        return true;
    }
    if id == FIRST + 2 {
        // 选择器运行自己的消息循环，必须在全局状态借用之外打开。
        let Some(choice) = crate::hotkey_dialog::choose_system(owner) else { return true; };
        let base = crate::APP_STATE.with(|cell| cell.try_borrow().ok()?.as_ref().map(|app| app.base_dir.clone()));
        let Some(base) = base else { return true; };
        let icon_key = crate::system_icons::relative_path(choice.target, choice.args);
        let icon = crate::skin_assets::load_custom_icon_16(&base.join(icon_key));
        select_edit_target_kind(owner, choice.kind);
        for (id, value) in [(ID_EDIT_TITLE, choice.label), (ID_EDIT_PATH, choice.target),
            (ID_EDIT_ARGS, choice.args), (ID_EDIT_DIR, ""), (ID_EDIT_ICON, icon_key)] {
            set_ctrl_text(owner, id, value);
        }
        crate::APP_STATE.with(|cell| {
            if let Ok(mut guard) = cell.try_borrow_mut() {
                if let Some(app) = guard.as_mut() {
                    if let crate::renderer::ActiveModal::EditShortcut(editor) = &mut app.modal {
                        editor.target_kind_hint = Some(choice.kind);
                        editor.pending_icon_16 = icon;
                    }
                }
            }
        });
        refresh_edit_icons(owner);
        return true;
    }
    if (FIRST..PATH).contains(&id) {
        let kind = [crate::targets::TargetKind::File, crate::targets::TargetKind::Folder,
            crate::targets::TargetKind::System, crate::targets::TargetKind::Web][(id-FIRST) as usize];
        select_edit_target_kind(owner, kind);
        return true;
    }
    if id != PATH { return false; }
    let base=crate::APP_STATE.with(|cell| cell.try_borrow().ok()?.as_ref().map(|app|app.base_dir.clone()));
    let Some(base)=base else { return true; };
    let current=SendMessageW(GetDlgItem(owner,ID_EDIT_PATH_MODE),CB_GETCURSEL,0,0);
    let mode=if current==1 { crate::targets::PathMode::Relative } else { crate::targets::PathMode::Absolute };
    let Some(mode)=choose_path_mode(owner,GetDlgItem(owner,PATH),mode) else { return true; };
    let choice=if mode==crate::targets::PathMode::Relative { 1 } else { 2 };
    if choice>0 {
        SendMessageW(GetDlgItem(owner,ID_EDIT_PATH_MODE),CB_SETCURSEL,(2-choice) as usize,0);
        normalize_edit_paths(owner,&base);
        refresh(owner,true);
    }
    true
}

/// 路径模式菜单按当前值打钩。
pub unsafe fn choose_path_mode(owner:HWND,button:HWND,current:crate::targets::PathMode)->Option<crate::targets::PathMode> {
    let mut rect=mem::zeroed(); GetWindowRect(button, &mut rect);
    let menu=CreatePopupMenu();
    if menu==0 { return None; }
    for (index,label) in ["相对路径", "绝对路径"].iter().enumerate() {
        AppendMenuW(menu, MF_STRING | if current == if index==0 { crate::targets::PathMode::Relative } else { crate::targets::PathMode::Absolute } { MF_CHECKED } else { 0 },
            index+1, to_wide(label).as_ptr());
    }
    let choice=TrackPopupMenuEx(menu,TPM_RETURNCMD|TPM_NONOTIFY,rect.left,rect.bottom,owner,ptr::null());
    DestroyMenu(menu);
    match choice { 1=>Some(crate::targets::PathMode::Relative),2=>Some(crate::targets::PathMode::Absolute),_=>None }
}

pub unsafe fn draw(d: &DRAWITEMSTRUCT) -> bool {
    let index=d.CtlID as i32-FIRST;
    if !(0..4).contains(&index) { return false; }
    let selected=SendMessageW(GetDlgItem(GetParent(d.hwndItem),ID_EDIT_KIND),CB_GETCURSEL,0,0)==index as isize;
    draw_type(d,index as usize,selected);
    true
}

/// 自定义添加和热键编辑共用同一组图标及选中效果。
pub unsafe fn draw_type(d: &DRAWITEMSTRUCT,index:usize,selected:bool) {
    let bg=if selected { 0x00E9C984 } else { crate::advanced_style::PAGE };
    let brush=CreateSolidBrush(bg); FillRect(d.hDC,&d.rcItem,brush); DeleteObject(brush as _);
    if selected || d.itemState & ODS_FOCUS != 0 {
        FrameRect(d.hDC,&d.rcItem,GetSysColorBrush(COLOR_HIGHLIGHT));
    }
    static ICONS:OnceLock<[Option<crate::skin_assets::RgbaSurface>;4]>=OnceLock::new();
    let icons=ICONS.get_or_init(|| [crate::optional_icons::CTX_ADD_FILE,crate::optional_icons::CTX_ADD_DIR,
        crate::optional_icons::CTX_ADD_SYS,crate::optional_icons::CTX_SEARCH].map(|bytes| {
        let image=image::load_from_memory(bytes).ok()?.to_rgba8();
        Some(crate::skin_assets::RgbaSurface::from_pixels(image.width(),image.height(),image.pixels().map(|p|p.0).collect()))
    }));
    let x=d.rcItem.left+(d.rcItem.right-d.rcItem.left-16)/2;
    let y=d.rcItem.top+(d.rcItem.bottom-d.rcItem.top-16)/2;
    if index == 3 {
        // 网页使用地球标识，避免与搜索入口混淆。
        let pen=CreatePen(PS_SOLID,1,0x00B07020);
        let old_pen=SelectObject(d.hDC,pen);
        let old_brush=SelectObject(d.hDC,GetStockObject(NULL_BRUSH));
        Ellipse(d.hDC,x,y,x+16,y+16);
        Ellipse(d.hDC,x+4,y,x+12,y+16);
        MoveToEx(d.hDC,x,y+8,ptr::null_mut()); LineTo(d.hDC,x+16,y+8);
        SelectObject(d.hDC,old_brush); SelectObject(d.hDC,old_pen); DeleteObject(pen);
    } else if index < 3 && icons[index].is_some() {
        let icon=icons[index].as_ref().unwrap();
        blit_surface_on_bg(d.hDC,icon,x,y,16,16,[bg as u8,(bg>>8) as u8,(bg>>16) as u8]);
    } else {
        // 缺失外部贴图时绘制文件、目录和系统图标，保持纯图标入口。
        let pen=CreatePen(PS_SOLID,1,0x00805020);
        let old_pen=SelectObject(d.hDC,pen);
        let fill=CreateSolidBrush(if index==1 { 0x0060D8F8 } else { 0x00F8F0D8 });
        let old_brush=SelectObject(d.hDC,fill);
        match index {
            0 => {
                Rectangle(d.hDC,x+3,y+1,x+13,y+15);
                MoveToEx(d.hDC,x+5,y+6,ptr::null_mut()); LineTo(d.hDC,x+11,y+6);
                MoveToEx(d.hDC,x+5,y+9,ptr::null_mut()); LineTo(d.hDC,x+11,y+9);
            }
            1 => { Rectangle(d.hDC,x+1,y+3,x+8,y+7); Rectangle(d.hDC,x+1,y+6,x+15,y+14); }
            4 => {
                MoveToEx(d.hDC,x+2,y+2,ptr::null_mut()); LineTo(d.hDC,x+14,y+2);
                MoveToEx(d.hDC,x+8,y+2,ptr::null_mut()); LineTo(d.hDC,x+8,y+15);
            }
            _ => {
                for row in 0..2 { for col in 0..2 {
                    Rectangle(d.hDC,x+1+col*8,y+1+row*8,x+7+col*8,y+7+row*8);
                } }
            }
        }
        SelectObject(d.hDC,old_brush); SelectObject(d.hDC,old_pen);
        DeleteObject(fill); DeleteObject(pen);
    }
}
