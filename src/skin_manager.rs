//! 皮肤管理器的本地/网络页、等比预览和原生滚动条。
use crate::{
    config::SkinEntry,
    native_dialogs::{self, create_ctrl},
    skin_assets::RgbaSurface,
    to_wide, AppState, APP_STATE,
};
use std::os::windows::fs::MetadataExt;
use std::{cell::RefCell, mem, path::PathBuf, ptr};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{
        Controls::*,
        Input::KeyboardAndMouse::EnableWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub const TAB: i32 = 1004;
pub const DELETE: i32 = 1005;
pub const PREVIEW: i32 = 1006;
const TITLE: i32 = 1009;
const NETWORK: i32 = 1010;
thread_local! {static PREVIEW_CACHE:RefCell<Option<(PathBuf,RgbaSurface)>>=const{RefCell::new(None)};}

pub unsafe fn populate(hwnd: HWND, font: HFONT, app: &AppState) {
    let tab = create_ctrl(
        hwnd,
        font,
        "SysTabControl32",
        "",
        0,
        WS_TABSTOP,
        12,
        8,
        164,
        28,
        TAB,
    );
    for (i, label) in ["本地", "网络"].into_iter().enumerate() {
        let mut text = to_wide(label);
        let mut item: TCITEMW = mem::zeroed();
        item.mask = TCIF_TEXT;
        item.pszText = text.as_mut_ptr();
        SendMessageW(tab, TCM_INSERTITEMW, i, &item as *const _ as LPARAM);
    }
    let list = create_ctrl(
        hwnd,
        font,
        "LISTBOX",
        "",
        0,
        WS_BORDER
            | WS_VSCROLL
            | WS_TABSTOP
            | (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_HASSTRINGS) as u32,
        12,
        38,
        152,
        588,
        native_dialogs::ID_SKIN_LIST,
    );
    crate::dialog_scrollbars::install_persistent(list);
    SendMessageW(list, LB_SETITEMHEIGHT, 0, 14);
    for skin in &app.skins {
        SendMessageW(
            list,
            LB_ADDSTRING,
            0,
            to_wide(&skin.name).as_ptr() as LPARAM,
        );
    }
    SendMessageW(list, LB_SETCURSEL, app.selected_skin_index, 0);
    create_ctrl(
        hwnd,
        font,
        "STATIC",
        "皮肤详情",
        0,
        0,
        206,
        10,
        500,
        22,
        TITLE,
    );
    create_ctrl(
        hwnd, font, "STATIC", "", 0, 0x000D, 206, 38, 540, 456, PREVIEW,
    );
    let details = app
        .skins
        .get(app.selected_skin_index)
        .map(details)
        .unwrap_or_default();
    let edit = create_ctrl(
        hwnd,
        font,
        "EDIT",
        &details,
        0,
        WS_VSCROLL | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
        206,
        506,
        524,
        100,
        native_dialogs::ID_SKIN_AUTHOR_EDIT,
    );
    crate::dialog_scrollbars::install_persistent(edit);
    SetWindowSubclass(edit, Some(detail_proc), 0x4b5353, 0);
    sync_detail_scrollbar(edit);
    create_ctrl(
        hwnd,
        font,
        "STATIC",
        "网络皮肤源待开发",
        0,
        0,
        206,
        62,
        500,
        48,
        NETWORK,
    );
    ShowWindow(GetDlgItem(hwnd, NETWORK), SW_HIDE);
    create_ctrl(
        hwnd,
        font,
        "BUTTON",
        "应用(&A)",
        0,
        WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
        576,
        606,
        78,
        26,
        native_dialogs::ID_SKIN_APPLY,
    );
    create_ctrl(
        hwnd,
        font,
        "BUTTON",
        "删除(&D)",
        0,
        WS_TABSTOP,
        664,
        606,
        78,
        26,
        DELETE,
    );
    create_ctrl(
        hwnd,
        font,
        "BUTTON",
        "关闭(&C)",
        0,
        WS_TABSTOP,
        664,
        642,
        78,
        26,
        IDCANCEL,
    );
    if let Some(skin) = app.skins.get(app.selected_skin_index) {
        update_title(hwnd, &skin.name);
    }
}

/// 说明区仅在内容超出可见高度时显示原生滚动条。
unsafe fn sync_detail_scrollbar(hwnd: HWND) {
    let mut area: RECT = mem::zeroed();
    GetClientRect(hwnd, &mut area);
    let dc = GetDC(hwnd);
    if dc == 0 { return; }
    let font = SendMessageW(hwnd, WM_GETFONT, 0, 0);
    let old = if font != 0 { SelectObject(dc, font) } else { 0 };
    let mut metrics: TEXTMETRICW = mem::zeroed();
    let measured = GetTextMetricsW(dc, &mut metrics) != 0;
    if old != 0 { SelectObject(dc, old); }
    ReleaseDC(hwnd, dc);
    if !measured { return; }
    let lines = SendMessageW(hwnd, EM_GETLINECOUNT, 0, 0) as i32;
    let needed = lines * metrics.tmHeight.max(1) > area.bottom - area.top;
    let visible = GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_VSCROLL != 0;
    if visible != needed { ShowScrollBar(hwnd, SB_VERT, needed as i32); }
}

unsafe extern "system" fn detail_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM, id: usize, _: usize) -> LRESULT {
    if msg == WM_NCDESTROY { RemoveWindowSubclass(hwnd, Some(detail_proc), id); }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if matches!(msg, WM_SIZE | WM_SETTEXT) { sync_detail_scrollbar(hwnd); }
    result
}

pub unsafe fn update_title(hwnd: HWND, name: &str) {
    native_dialogs::set_ctrl_text(hwnd, TITLE, &format!("皮肤详情：{name}"));
}

/// 缩略图只缩放到能完整容纳的尺寸，横纵比例始终保持一致。
pub fn fit_preview(source: (u32, u32), area: (i32, i32)) -> (i32, i32) {
    if source.0 == 0 || source.1 == 0 || area.0 <= 0 || area.1 <= 0 {
        return (0, 0);
    }
    let scale = (area.0 as f64 / source.0 as f64).min(area.1 as f64 / source.1 as f64);
    (
        (source.0 as f64 * scale).round().max(1.0) as i32,
        (source.1 as f64 * scale).round().max(1.0) as i32,
    )
}

pub fn details(entry: &SkinEntry) -> String {
    let mut author = None;
    let mut date = None;
    let mut description = Vec::new();
    for line in entry
        .author_info
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let split = line.split_once(['：', ':']);
        if let Some((key, value)) = split {
            match key.trim().to_lowercase().as_str() {
                "作者" | "皮肤作者" | "author" => {
                    author = Some(value.trim().to_string());
                    continue;
                }
                "时间" | "日期" | "制作时间" | "date" => {
                    date = Some(value.trim().to_string());
                    continue;
                }
                "描述" | "说明" | "description" => {
                    description.push(value.trim().to_string());
                    continue;
                }
                _ => {}
            }
        }
        if (line.starts_with("19") || line.starts_with("20"))
            && line.chars().filter(|c| c.is_ascii_digit()).count() >= 6
            && date.is_none()
        {
            date = Some(line.into());
        } else {
            description.push(line.into());
        }
    }
    format!(
        "作者：{}\r\n时间：{}\r\n描述：{}",
        author
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未知".into()),
        date.filter(|s| !s.is_empty())
            .unwrap_or_else(|| "未知".into()),
        if description.is_empty() {
            "暂无描述".into()
        } else {
            description.join("\r\n")
        }
    )
}

pub unsafe fn arrange(hwnd: HWND, w: i32, h: i32, split: i32) {
    // 先批量提交全部控件位置，避免每移动一个控件就显示一次不完整布局。
    let mut positions = Vec::with_capacity(12);
    let mut move_to = |id, x, y, width, height| {
        positions.push((GetDlgItem(hwnd, id), x, y, width, height));
    };
    move_to(TAB, 12, 8, split - 24, 28);
    move_to(native_dialogs::ID_SKIN_LIST, 12, 30, split - 24, h - 82);
    move_to(TITLE, split + 12, 10, w - split - 24, 22);
    move_to(PREVIEW, split + 12, 38, w - split - 24, (h - 172).max(40));
    move_to(
        native_dialogs::ID_SKIN_AUTHOR_EDIT,
        split + 12,
        h - 124,
        w - split - 24,
        70,
    );
    move_to(NETWORK, split + 12, 62, w - split - 24, 48);
    move_to(native_dialogs::ID_SKIN_APPLY, w - 276, h - 40, 78, 26);
    move_to(DELETE, w - 188, h - 40, 78, 26);
    move_to(IDCANCEL, w - 100, h - 40, 78, 26);
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOCOPYBITS | SWP_NOREDRAW;
    let mut batch = BeginDeferWindowPos(positions.len() as i32);
    for &(control, x, y, width, height) in &positions {
        if batch == 0 { break; }
        batch = DeferWindowPos(batch, control, 0, x, y, width, height, flags);
    }
    if batch == 0 || EndDeferWindowPos(batch) == 0 {
        // 批量布局分配失败时完整重做，不能遗漏此前尚未提交的位置。
        for &(control, x, y, width, height) in &positions {
            SetWindowPos(control, 0, x, y, width, height, flags);
        }
    }
    // 分隔条拖动后必须擦除旧控件区域，在本窗口合成缓冲中统一重绘，避免残影和擦除闪烁。
    RedrawWindow(hwnd, ptr::null(), 0, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN);
}

pub unsafe fn paint_splitter(hwnd: HWND, dc: HDC) {
    let split = crate::dialog_layout::skin_split(hwnd);
    let mut client: RECT = mem::zeroed();
    GetClientRect(hwnd, &mut client);
    let brush = CreateSolidBrush(0x00dc_d3c9);
    FillRect(
        dc,
        &RECT {
            left: split - 3,
            top: 8,
            right: split - 2,
            bottom: client.bottom - 50,
        },
        brush,
    );
    DeleteObject(brush);
}

pub unsafe fn notify(hwnd: HWND, param: LPARAM) -> bool {
    if param == 0 {
        return false;
    }
    let header = &*(param as *const NMHDR);
    if header.idFrom != TAB as usize || header.code != TCN_SELCHANGE {
        return false;
    }
    let local = SendMessageW(GetDlgItem(hwnd, TAB), TCM_GETCURSEL, 0, 0) == 0;
    for id in [
        native_dialogs::ID_SKIN_LIST,
        PREVIEW,
        native_dialogs::ID_SKIN_AUTHOR_EDIT,
    ] {
        ShowWindow(GetDlgItem(hwnd, id), if local { SW_SHOW } else { SW_HIDE });
    }
    ShowWindow(
        GetDlgItem(hwnd, NETWORK),
        if local { SW_HIDE } else { SW_SHOW },
    );
    for id in [native_dialogs::ID_SKIN_APPLY, DELETE] {
        EnableWindow(GetDlgItem(hwnd, id), local as i32);
    }
    let name = APP_STATE.with(|cell| {
        cell.try_borrow().ok().and_then(|guard| {
            let app = guard.as_ref()?;
            Some(app.skins.get(app.selected_skin_index)?.name.clone())
        })
    });
    if local {
        if let Some(name) = name {
            update_title(hwnd, &name);
        }
    } else {
        native_dialogs::set_ctrl_text(hwnd, TITLE, "网络皮肤");
    }
    InvalidateRect(hwnd, ptr::null(), 1);
    true
}

pub unsafe fn draw(draw: &DRAWITEMSTRUCT, app: &AppState) -> bool {
    let id = draw.CtlID as i32;
    if ![native_dialogs::ID_SKIN_LIST, PREVIEW].contains(&id) {
        return false;
    }
    let background = GetSysColor(COLOR_BTNFACE);
    let rgb = background.to_le_bytes();
    FillRect(
        draw.hDC,
        &draw.rcItem,
        GetSysColorBrush(COLOR_BTNFACE),
    );
    if id == native_dialogs::ID_SKIN_LIST {
        if let Some(skin) = app.skins.get(draw.itemID as usize) {
            let selected = draw.itemState & ODS_SELECTED != 0;
            if selected {
                FillRect(draw.hDC, &draw.rcItem, GetSysColorBrush(COLOR_HIGHLIGHT));
                SetTextColor(draw.hDC, GetSysColor(COLOR_HIGHLIGHTTEXT));
            }
            let mut area = draw.rcItem;
            area.left += 3;
            DrawTextW(
                draw.hDC,
                to_wide(&skin.name).as_ptr(),
                -1,
                &mut area,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            );
        }
    } else if id == PREVIEW {
        let image = app
            .skins
            .get(app.selected_skin_index)
            .and_then(|s| s.preview_gif_path.as_ref())
            .and_then(|path| {
                PREVIEW_CACHE.with(|cell| {
                    let mut cache = cell.try_borrow_mut().ok()?;
                    if cache.as_ref().is_none_or(|(old, _)| old != path) {
                        *cache =
                            RgbaSurface::load_file(path).map(|surface| (path.clone(), surface));
                    }
                    cache.as_ref().map(|(_, image)| image.clone())
                })
            });
        if let Some(image) = image {
            let area = (
                draw.rcItem.right - draw.rcItem.left,
                draw.rcItem.bottom - draw.rcItem.top,
            );
            let (w, h) = fit_preview((image.width, image.height), area);
            native_dialogs::blit_surface_on_bg(
                draw.hDC,
                &image,
                draw.rcItem.left + (area.0 - w) / 2,
                draw.rcItem.top + (area.1 - h) / 2,
                w,
                h,
                [rgb[0], rgb[1], rgb[2]],
            );
        } else {
            let mut rect = draw.rcItem;
            DrawTextW(
                draw.hDC,
                to_wide("暂无皮肤预览").as_ptr(),
                -1,
                &mut rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
    true
}

pub unsafe fn delete(hwnd: HWND) {
    let snapshot = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let app = guard.as_ref()?;
        Some((
            app.base_dir.clone(),
            app.skins.get(app.selected_skin_index)?.clone(),
            app.skins.len(),
            app.selected_skin_index == app.active_skin_index,
        ))
    });
    let Some((base, skin, count, active)) = snapshot else {
        return;
    };
    if count <= 1 {
        crate::advanced_runtime::message(hwnd, "至少需要保留一款皮肤。");
        return;
    }
    if !crate::advanced_runtime::confirm(hwnd, &format!("确定删除皮肤“{}”及其文件吗？", skin.name))
    {
        return;
    }
    let safe = (|| {
        let root = std::fs::canonicalize(base.join("skin")).ok()?;
        let target = std::fs::canonicalize(&skin.dir_path).ok()?;
        let metadata = std::fs::symlink_metadata(&skin.dir_path).ok()?;
        (target.parent() == Some(root.as_path()) && metadata.file_attributes() & 0x400 == 0)
            .then_some(())
    })();
    if safe.is_none() {
        crate::advanced_runtime::message(hwnd, "皮肤目录不在有效的本地皮肤根目录中。");
        return;
    }
    if active {
        let changed = APP_STATE.with(|cell| {
            let mut guard = cell.try_borrow_mut().ok()?;
            let app = guard.as_mut()?;
            let next = app.skins.iter().position(|s| s.name != skin.name)?;
            Some((app.switch_skin(next)?, app.main_hwnd))
        });
        let Some((region, main)) = changed else {
            crate::advanced_runtime::message(hwnd, "其他皮肤无法加载，已取消删除。");
            return;
        };
        crate::apply_hrgn_safely(main, region);
        InvalidateRect(main, ptr::null(), 0);
    }
    if let Err(error) = std::fs::remove_dir_all(&skin.dir_path) {
        crate::advanced_runtime::message(hwnd, &format!("删除失败：{error}"));
        return;
    }
    let updated = APP_STATE.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        let active = app.skins.get(app.active_skin_index)?.name.clone();
        app.skins = crate::config::scan_skins(&base);
        app.active_skin_index = app.skins.iter().position(|s| s.name == active).unwrap_or(0);
        app.selected_skin_index = app
            .selected_skin_index
            .min(app.skins.len().saturating_sub(1));
        Some((app.skins.clone(), app.selected_skin_index))
    });
    if let Some((skins, selected)) = updated {
        let list = GetDlgItem(hwnd, native_dialogs::ID_SKIN_LIST);
        SendMessageW(list, LB_RESETCONTENT, 0, 0);
        for skin in &skins {
            SendMessageW(
                list,
                LB_ADDSTRING,
                0,
                to_wide(&skin.name).as_ptr() as LPARAM,
            );
        }
        SendMessageW(list, LB_SETCURSEL, selected, 0);
        if let Some(skin) = skins.get(selected) {
            update_title(hwnd, &skin.name);
            native_dialogs::set_ctrl_text(
                hwnd,
                native_dialogs::ID_SKIN_AUTHOR_EDIT,
                &details(skin),
            );
        }
        for id in [PREVIEW] {
            InvalidateRect(GetDlgItem(hwnd, id), ptr::null(), 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_preserves_ratio_for_wide_and_tall_images() {
        assert_eq!(fit_preview((400, 200), (300, 300)), (300, 150));
        assert_eq!(fit_preview((200, 400), (300, 300)), (150, 300));
        assert_eq!(fit_preview((0, 400), (300, 300)), (0, 0));
    }
    #[test]
    fn metadata_preserves_author_date_and_multiline_description() {
        let entry = SkinEntry {
            name: "测试".into(),
            dir_path: PathBuf::new(),
            setup_ini_path: PathBuf::new(),
            preview_gif_path: None,
            author_info: "作者：测试作者\n2007-12-17\n描述：第一行\n第二行".into(),
        };
        assert_eq!(
            details(&entry),
            "作者：测试作者\r\n时间：2007-12-17\r\n描述：第一行\r\n第二行"
        );
    }
}
