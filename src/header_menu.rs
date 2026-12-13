//! 栏目、分类标题的皮肤菜单和原生管理对话框。
use crate::{
    advanced::{AdvancedSettings, Key},
    model::{ColumnView, MenuIconKind, PopupMenuItem, ShortcutGroup},
    native_dialogs::create_ctrl,
    to_wide, ActiveModal, APP_STATE,
};
use std::{cell::Cell, ptr};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

pub const COLUMN_COUNT: usize = 12;
pub const CATEGORY_COUNT: usize = 3;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnAction {
    New,
    Sort,
    MoveCopy,
    Rename,
    Delete,
    LargeIcons,
    TitleRight,
    HideTitle,
    Horizontal,
    Spacing,
    SpecificView,
    Appearance,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CategoryAction {
    Left,
    Right,
    Delete,
}
fn item<A: Copy>(action: A, label: &str, icon: MenuIconKind, separator: bool) -> PopupMenuItem<A> {
    PopupMenuItem {
        action,
        label: label.into(),
        icon,
        custom_text_color: None,
        has_separator_below: separator,
    }
}
pub fn column_items(
    column: Option<&ShortcutGroup>,
    global: &AdvancedSettings,
) -> Vec<PopupMenuItem<ColumnAction>> {
    use ColumnAction::*;
    use MenuIconKind::*;
    let settings = column.map_or_else(|| global.clone(), |group| group.view.settings(global));
    vec![
        item(New, "新栏目(&A)", CtxAddDir, false),
        item(Sort, "栏目排序(&R)", ItemMoveTop, false),
        item(MoveCopy, "移动/复制(&C)…", ItemCopy, true),
        item(Rename, "修改标题(&M)…", ItemEdit, false),
        item(Delete, "删除本栏目(&D)", CtxDelCol, true),
        item(
            LargeIcons,
            "大图标",
            Checkbox(settings.enabled(Key::LargeIcons)),
            true,
        ),
        item(
            TitleRight,
            "标题居右",
            Checkbox(settings.enabled(Key::TitleRight)),
            false,
        ),
        item(
            HideTitle,
            "隐藏标题",
            Checkbox(settings.enabled(Key::HideTitle)),
            true,
        ),
        item(
            Horizontal,
            "允许横排",
            Checkbox(settings.enabled(Key::Horizontal)),
            true,
        ),
        item(Spacing, "间距调整…", None, false),
        item(SpecificView, "特定视图…", None, false),
        item(Appearance, "更多外观设置(&S)…", CtxAppearance, false),
    ]
}
pub fn category_items(category: usize, count: usize) -> Vec<PopupMenuItem<CategoryAction>> {
    let mut items = vec![
        item(CategoryAction::Left, "左移(&L)", MenuIconKind::None, false),
        item(CategoryAction::Right, "右移(&R)", MenuIconKind::None, true),
        item(
            CategoryAction::Delete,
            "删除(&D)",
            MenuIconKind::ItemDelete,
            false,
        ),
    ];
    items[2].custom_text_color = Some(crate::RgbColor::new(255, 0, 0));
    for (row, disabled) in [
        (0, category == 0),
        (1, category + 1 >= count),
        (2, count <= 1),
    ] {
        if disabled {
            items[row].custom_text_color = Some(crate::RgbColor::new(128, 128, 128));
        }
    }
    items
}

fn mutate_column(category_id: &str, column_id: &str, change: impl FnOnce(&mut ShortcutGroup)) {
    APP_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = guard.as_mut() else {
            return;
        };
        let Some(column) = app
            .categories
            .iter_mut()
            .find(|cat| cat.id == category_id)
            .and_then(|cat| cat.groups.iter_mut().find(|group| group.id == column_id))
        else {
            return;
        };
        change(column);
        app.selected_shortcuts.clear();
        app.advanced_window.shortcut_scroll = 0;
        app.persist_data();
    });
}

pub fn run_column(owner: HWND, category: usize, group: usize, action: ColumnAction) {
    let snapshot = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let app = guard.as_ref()?;
        let cat = app.categories.get(category)?;
        let column = cat.groups.get(group)?;
        Some((
            cat.id.clone(),
            column.id.clone(),
            column.view.clone(),
            column.view.settings(&app.user_cfg.advanced),
            app.categories
                .iter()
                .filter(|entry| entry.id != cat.id)
                .map(|cat| CategoryChoice {
                    id: cat.id.clone(),
                    name: cat.name.clone(),
                    icon: app
                        .builtin_icons
                        .category_icon(&cat.icon_name)
                        .resize_to(16, 16),
                })
                .collect::<Vec<_>>(),
        ))
    });
    let Some((category_id, column_id, view, settings, categories)) = snapshot else {
        return;
    };
    use ColumnAction::*;
    match action {
        New => unsafe {
            crate::column_dialog::create_column(owner, category);
        },
        Sort => {
            APP_STATE.with(|cell| {
                if let Ok(mut guard) = cell.try_borrow_mut() {
                    if let Some(app) = guard.as_mut() {
                        app.active_category = category;
                    }
                }
            });
            crate::show_centered_modal(ActiveModal::ColumnSort {
                selected_idx: group,
                dragging_idx: None,
            });
        }
        MoveCopy => {
            let mut prompt = Prompt::Transfer {
                categories,
                confirming: Cell::new(false),
                result: None,
            };
            if unsafe { show(owner, "移动/复制栏目", (160, 170), &mut prompt) } {
                if let Prompt::Transfer {
                    result: Some((destination, copy)),
                    ..
                } = prompt
                {
                    transfer_column(&category_id, &column_id, &destination, copy);
                }
            }
        }
        Rename => unsafe {
            crate::column_dialog::open(
                owner,
                category,
                group,
                crate::column_dialog::Action::Rename,
            );
        },
        Delete => crate::confirm_delete_column(owner, category, group),
        LargeIcons | TitleRight | HideTitle | Horizontal => {
            let key = match action {
                LargeIcons => Key::LargeIcons,
                TitleRight => Key::TitleRight,
                HideTitle => Key::HideTitle,
                _ => Key::Horizontal,
            };
            let value = !settings.enabled(key);
            mutate_column(&category_id, &column_id, |column| match action {
                LargeIcons => column.view.large_icons = Some(value),
                TitleRight => column.view.title_right = Some(value),
                HideTitle => column.view.hide_title = Some(value),
                _ => column.view.horizontal = Some(value),
            });
        }
        Spacing => {
            let before = settings.spacing_mode();
            if let Some((values, mode)) =
                unsafe { crate::advanced_prompt::spacing(owner, settings.spacing, before, None) }
            {
                mutate_column(&category_id, &column_id, |column| {
                    column.view.spacing = Some(values);
                    if mode != before {
                        let [large, hidden, right] = crate::advanced::spacing_options(mode);
                        if large != settings.enabled(Key::LargeIcons) { column.view.large_icons = Some(large); }
                        if hidden != settings.enabled(Key::HideTitle) { column.view.hide_title = Some(hidden); }
                        if right != settings.enabled(Key::TitleRight) { column.view.title_right = Some(right); }
                    }
                });
            }
        }
        SpecificView => {
            let mut prompt = Prompt::View {
                view,
                settings,
                result: None,
            };
            if unsafe { show(owner, "特定视图", (220, 158), &mut prompt) } {
                if let Prompt::View {
                    result: Some(view), ..
                } = prompt
                {
                    mutate_column(&category_id, &column_id, |column| column.view = view);
                }
            }
        }
        Appearance => {
            let draft = APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().ok()?;
                let app = guard.as_mut()?;
                app.advanced_window.advanced_page = 3;
                Some(app.user_cfg.advanced.clone())
            });
            if let Some(draft) = draft {
                crate::show_centered_modal(ActiveModal::Advanced(draft));
            }
        }
    }
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(owner, ptr::null(), 0);
    }
}

/// 移动保留 ID，复制重新分配栏目和快捷方式 ID；取消对话框不会调用此函数。
fn transfer_column(source: &str, column: &str, destination: &str, copy: bool) {
    APP_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = guard.as_mut() else {
            return;
        };
        let Some(from) = app.categories.iter().position(|cat| cat.id == source) else {
            return;
        };
        let Some(to) = app.categories.iter().position(|cat| cat.id == destination) else {
            return;
        };
        let Some(index) = app.categories[from]
            .groups
            .iter()
            .position(|group| group.id == column)
        else {
            return;
        };
        if from == to && !copy {
            return;
        }
        let mut group = app.categories[from].groups[index].clone();
        if copy {
            group.id = (1usize..)
                .map(|number| format!("col_{number}"))
                .find(|id| {
                    !app.categories
                        .iter()
                        .flat_map(|cat| &cat.groups)
                        .any(|group| &group.id == id)
                })
                .unwrap();
            let mut next = app.data_store.next_shortcut_number();
            for item in &mut group.items {
                item.id = format!("sc_{next}");
                next += 1;
            }
        } else {
            app.categories[from].groups.remove(index);
            let cat = &mut app.categories[from];
            cat.active_group_index = cat
                .active_group_index
                .saturating_sub(usize::from(index < cat.active_group_index))
                .min(cat.groups.len().saturating_sub(1));
        }
        group.category_id = destination.into();
        for item in &mut group.items {
            item.enter_column(destination, &group.id);
        }
        let cat = &mut app.categories[to];
        cat.groups.push(group);
        cat.active_group_index = cat.groups.len() - 1;
        app.active_category = to;
        app.selected_shortcuts.clear();
        app.advanced_window.shortcut_scroll = 0;
        app.persist_data();
    });
}

pub fn run_category(owner: HWND, category: usize, action: CategoryAction) {
    let snapshot = APP_STATE.with(|cell| {
        let guard = cell.try_borrow().ok()?;
        let app = guard.as_ref()?;
        let cat = app.categories.get(category)?;
        Some((cat.id.clone(), cat.name.clone(), app.categories.len()))
    });
    let Some((id, name, count)) = snapshot else {
        return;
    };
    if action == CategoryAction::Delete {
        if count <= 1 {
            return;
        }
        if !crate::advanced_runtime::confirm(
            owner,
            &format!("确定删除分类“{name}”及其全部栏目和快捷方式吗？\n原文件不受影响。"),
        ) {
            return;
        }
    }
    APP_STATE.with(|cell| {
        let Ok(mut guard) = cell.try_borrow_mut() else {
            return;
        };
        let Some(app) = guard.as_mut() else {
            return;
        };
        let Some(index) = app.categories.iter().position(|cat| cat.id == id) else {
            return;
        };
        let active = app
            .categories
            .get(app.active_category)
            .map(|cat| cat.id.clone());
        match action {
            CategoryAction::Left if index > 0 => app.categories.swap(index, index - 1),
            CategoryAction::Right if index + 1 < app.categories.len() => {
                app.categories.swap(index, index + 1)
            }
            CategoryAction::Delete if app.categories.len() > 1 => {
                app.categories.remove(index);
            }
            _ => return,
        }
        app.active_category = active
            .and_then(|active| app.categories.iter().position(|cat| cat.id == active))
            .unwrap_or(index.min(app.categories.len().saturating_sub(1)));
        app.selected_shortcuts.clear();
        app.advanced_window.shortcut_scroll = 0;
        app.persist_data();
    });
    unsafe {
        windows_sys::Win32::Graphics::Gdi::InvalidateRect(owner, ptr::null(), 0);
    }
}

struct CategoryChoice {
    id: String,
    name: String,
    icon: crate::skin_assets::RgbaSurface,
}
enum Prompt {
    Transfer {
        categories: Vec<CategoryChoice>,
        confirming: Cell<bool>,
        result: Option<(String, bool)>,
    },
    View {
        view: ColumnView,
        settings: AdvancedSettings,
        result: Option<ColumnView>,
    },
}
const LIST: i32 = 4400;
const COPY: i32 = 4401;
const MOVE: i32 = 4402;
const CONFIRM_TARGET: u32 = WM_APP + 74;
const INHERIT: i32 = 4410;
const CHECK: i32 = 4420;
unsafe fn show(owner: HWND, title: &str, size: (u16, u16), prompt: &mut Prompt) -> bool {
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_CENTER as u32;
    let mut template = vec![
        style as u16,
        (style >> 16) as u16,
        0,
        0,
        0,
        0,
        0,
        size.0,
        size.1,
        0,
        0,
    ];
    template.extend(to_wide(title));
    crate::dialog_lifecycle::show_modal(
        GetModuleHandleW(ptr::null()),
        template.as_ptr().cast(),
        owner,
        Some(prompt_proc),
        prompt as *mut _ as isize,
    ) == IDOK as isize
}
unsafe extern "system" fn prompt_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if msg == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
        let prompt = &*(lp as *const Prompt);
        let font = GetStockObject(DEFAULT_GUI_FONT);
        let (w, h) = match prompt {
            Prompt::Transfer { categories, .. } => {
                let radio = create_ctrl(
                    hwnd,
                    font,
                    "BUTTON",
                    "移动到",
                    0,
                    WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON as u32,
                    16,
                    16,
                    64,
                    20,
                    MOVE,
                );
                SendMessageW(radio, BM_SETCHECK, 1, 0);
                create_ctrl(
                    hwnd,
                    font,
                    "BUTTON",
                    "复制到",
                    0,
                    WS_TABSTOP | BS_AUTORADIOBUTTON as u32,
                    80,
                    16,
                    64,
                    20,
                    COPY,
                );
                let list = create_ctrl(
                    hwnd,
                    font,
                    "LISTBOX",
                    "",
                    WS_EX_CLIENTEDGE,
                    WS_TABSTOP
                        | WS_VSCROLL
                        | (LBS_NOTIFY | LBS_HASSTRINGS | LBS_OWNERDRAWFIXED | LBS_NOINTEGRALHEIGHT)
                            as u32,
                    16,
                    40,
                    288,
                    248,
                    LIST,
                );
                SendMessageW(list, LB_SETITEMHEIGHT, 0, 20);
                for category in categories {
                    SendMessageW(
                        list,
                        LB_ADDSTRING,
                        0,
                        to_wide(&category.name).as_ptr() as isize,
                    );
                }
                windows_sys::Win32::UI::Shell::SetWindowSubclass(
                    list,
                    Some(target_list_proc),
                    1,
                    0,
                );
                (320, 340)
            }
            Prompt::View { view, settings, .. } => {
                let inherit = create_ctrl(
                    hwnd,
                    font,
                    "BUTTON",
                    "跟随全局外观设置",
                    0,
                    WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                    16,
                    16,
                    295,
                    24,
                    INHERIT,
                );
                SendMessageW(inherit, BM_SETCHECK, view.is_default() as usize, 0);
                for (index, (key, label)) in [
                    (Key::LargeIcons, "大图标"),
                    (Key::TitleRight, "标题居右"),
                    (Key::HideTitle, "隐藏标题"),
                    (Key::Horizontal, "允许横排"),
                ]
                .into_iter()
                .enumerate()
                {
                    let ctrl = create_ctrl(
                        hwnd,
                        font,
                        "BUTTON",
                        label,
                        0,
                        WS_TABSTOP | BS_AUTOCHECKBOX as u32,
                        30,
                        50 + index as i32 * 30,
                        275,
                        24,
                        CHECK + index as i32,
                    );
                    SendMessageW(ctrl, BM_SETCHECK, settings.enabled(key) as usize, 0);
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                        ctrl,
                        (!view.is_default()) as i32,
                    );
                }
                (330, 234)
            }
        };
        let transfer = matches!(prompt, Prompt::Transfer { .. });
        if !transfer {
            create_ctrl(
                hwnd,
                font,
                "BUTTON",
                "确定",
                0,
                WS_TABSTOP | BS_DEFPUSHBUTTON as u32,
                w - 178,
                h - 35,
                76,
                26,
                IDOK,
            );
        }
        create_ctrl(
            hwnd,
            font,
            "BUTTON",
            "取消",
            0,
            WS_TABSTOP,
            if transfer { 232 } else { w - 92 },
            if transfer { 304 } else { h - 35 },
            if transfer { 72 } else { 76 },
            if transfer { 22 } else { 26 },
            IDCANCEL,
        );
        if transfer {
            let empty = [0u16];
            for id in [MOVE, COPY, LIST, IDCANCEL] {
                windows_sys::Win32::UI::Controls::SetWindowTheme(
                    GetDlgItem(hwnd, id),
                    empty.as_ptr(),
                    empty.as_ptr(),
                );
            }
        }
        // DLGTEMPLATE 使用对话框单位；按控件的像素布局校正客户区，避免额外留白。
        let mut bounds = std::mem::zeroed();
        let mut client = std::mem::zeroed();
        GetWindowRect(hwnd, &mut bounds);
        GetClientRect(hwnd, &mut client);
        let extra_w = w - client.right;
        let extra_h = h - client.bottom;
        SetWindowPos(
            hwnd,
            0,
            bounds.left - extra_w / 2,
            bounds.top - extra_h / 2,
            bounds.right - bounds.left + extra_w,
            bounds.bottom - bounds.top + extra_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        if !transfer {
            crate::dialog_layout::install(hwnd, false);
        }
        #[cfg(test)]
        crate::dialog_tests::arm(hwnd);
        return 1;
    }
    #[cfg(test)]
    if msg == WM_TIMER && crate::dialog_tests::step(hwnd, wp) {
        return 1;
    }
    if msg == WM_CLOSE {
        EndDialog(hwnd, IDCANCEL as isize);
        return 1;
    }
    if msg == WM_DRAWITEM {
        return draw_category(lp);
    }
    if msg == CONFIRM_TARGET {
        return confirm_transfer(hwnd);
    }
    if msg == WM_COMMAND {
        let id = (wp & 0xffff) as i32;
        if id == IDCANCEL {
            EndDialog(hwnd, IDCANCEL as isize);
            return 1;
        }
        if matches!(id, MOVE | COPY) {
            SendMessageW(
                GetDlgItem(hwnd, MOVE),
                BM_SETCHECK,
                (id == MOVE) as usize,
                0,
            );
            SendMessageW(
                GetDlgItem(hwnd, COPY),
                BM_SETCHECK,
                (id == COPY) as usize,
                0,
            );
            return 1;
        }
        if id == LIST && ((wp >> 16) & 0xffff) as u32 == LBN_SELCHANGE {
            PostMessageW(hwnd, CONFIRM_TARGET, 0, 0);
            return 1;
        }
        if id == INHERIT {
            let enabled = SendMessageW(GetDlgItem(hwnd, INHERIT), BM_GETCHECK, 0, 0) == 0;
            for index in 0..4 {
                windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                    GetDlgItem(hwnd, CHECK + index),
                    enabled as i32,
                );
            }
            return 1;
        }
        if id == IDOK {
            let data = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Prompt;
            if matches!(data.as_ref(), Some(Prompt::Transfer { .. })) {
                return confirm_transfer(hwnd);
            }
            let prompt = &mut *data;
            match prompt {
                Prompt::Transfer { .. } => return 1,
                Prompt::View { view, result, .. } => {
                    let value = |index| {
                        Some(SendMessageW(GetDlgItem(hwnd, CHECK + index), BM_GETCHECK, 0, 0) != 0)
                    };
                    *result = Some(
                        if SendMessageW(GetDlgItem(hwnd, INHERIT), BM_GETCHECK, 0, 0) != 0 {
                            ColumnView::default()
                        } else {
                            ColumnView {
                                large_icons: value(0),
                                title_right: value(1),
                                hide_title: value(2),
                                horizontal: value(3),
                                spacing: view.spacing,
                            }
                        },
                    );
                }
            }
            EndDialog(hwnd, IDOK as isize);
            return 1;
        }
    }
    0
}

/// 先取出确认框需要的信息，确认期间不持有表单或 APP_STATE 的借用。
unsafe fn confirm_transfer(hwnd: HWND) -> isize {
    let selection = {
        let Some(Prompt::Transfer {
            categories,
            confirming,
            ..
        }) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Prompt).as_ref()
        else {
            return 1;
        };
        if confirming.get() {
            return 1;
        }
        let index = SendMessageW(GetDlgItem(hwnd, LIST), LB_GETCURSEL, 0, 0);
        usize::try_from(index)
            .ok()
            .and_then(|index| categories.get(index))
            .map(|category| {
                confirming.set(true);
                (category.id.clone(), category.name.clone())
            })
    };
    let Some((id, name)) = selection else {
        return 1;
    };
    let copy = SendMessageW(GetDlgItem(hwnd, COPY), BM_GETCHECK, 0, 0) != 0;
    let verb = if copy { "复制" } else { "移动" };
    let text = format!("确定{verb}该栏目到类别 <{name}> 吗？");
    let accepted = MessageBoxW(
        hwnd,
        to_wide(&text).as_ptr(),
        to_wide("快速启动").as_ptr(),
        MB_OKCANCEL | MB_ICONINFORMATION,
    ) == IDOK;
    let prompt = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Prompt);
    if let Prompt::Transfer {
        result, confirming, ..
    } = prompt
    {
        confirming.set(false);
        if !accepted {
            return 1;
        }
        *result = Some((id, copy));
        EndDialog(hwnd, IDOK as isize);
    }
    1
}

unsafe fn draw_category(lp: LPARAM) -> isize {
    use windows_sys::Win32::{
        Graphics::Gdi::*,
        UI::Controls::{DRAWITEMSTRUCT, ODS_SELECTED},
    };
    let Some(draw) = (lp as *const DRAWITEMSTRUCT).as_ref() else {
        return 0;
    };
    if draw.CtlID as i32 != LIST {
        return 0;
    }
    let Some(Prompt::Transfer { categories, .. }) =
        (GetWindowLongPtrW(GetParent(draw.hwndItem), GWLP_USERDATA) as *const Prompt).as_ref()
    else {
        return 0;
    };
    FillRect(draw.hDC, &draw.rcItem, GetSysColorBrush(COLOR_WINDOW));
    if let Some(category) = categories.get(draw.itemID as usize) {
        let area = draw.rcItem;
        let [r, g, b, _] = GetSysColor(COLOR_WINDOW).to_le_bytes();
        crate::native_dialogs::blit_surface_on_bg(
            draw.hDC,
            &category.icon,
            area.left + 2,
            area.top + 2,
            16,
            16,
            [r, g, b],
        );
        let font = SelectObject(draw.hDC, SendMessageW(draw.hwndItem, WM_GETFONT, 0, 0));
        let mode = SetBkMode(draw.hDC, TRANSPARENT as i32);
        let color = SetTextColor(
            draw.hDC,
            if draw.itemState & ODS_SELECTED != 0 {
                0x00ff0000
            } else {
                GetSysColor(COLOR_WINDOWTEXT)
            },
        );
        let mut text = area;
        text.left += 20;
        DrawTextW(
            draw.hDC,
            to_wide(&category.name).as_ptr(),
            -1,
            &mut text,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        SetTextColor(draw.hDC, color);
        SetBkMode(draw.hDC, mode);
        SelectObject(draw.hDC, font);
    }
    1
}

unsafe extern "system" fn target_list_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> isize {
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::{
            Input::KeyboardAndMouse::VK_RETURN,
            Shell::{DefSubclassProc, RemoveWindowSubclass},
        },
    };
    if msg == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(target_list_proc), id);
    }
    if msg == WM_KEYDOWN && wp as u16 == VK_RETURN {
        PostMessageW(GetParent(hwnd), CONFIRM_TARGET, 0, 0);
        return 0;
    }
    let result = DefSubclassProc(hwnd, msg, wp, lp);
    if msg == WM_LBUTTONUP {
        let index = SendMessageW(hwnd, LB_GETCURSEL, 0, 0);
        let mut row: RECT = std::mem::zeroed();
        if index >= 0
            && SendMessageW(
                hwnd,
                LB_GETITEMRECT,
                index as usize,
                &mut row as *mut _ as isize,
            ) != LB_ERR as isize
        {
            let x = lp as i16 as i32;
            let y = (lp >> 16) as i16 as i32;
            if x >= row.left && x < row.right && y >= row.top && y < row.bottom {
                PostMessageW(GetParent(hwnd), CONFIRM_TARGET, 0, 0);
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        dialog_tests::{capture, enable, queue},
        model::AppDataStore,
        renderer::*,
        search::SearchScope,
    };
    use std::path::PathBuf;
    use windows_sys::Win32::UI::{Controls::*, Input::KeyboardAndMouse::GetCapture};

    #[test]
    fn menus_match_header_actions_without_encryption() {
        let columns = column_items(None, &AdvancedSettings::default());
        assert_eq!(columns.len(), COLUMN_COUNT);
        assert_eq!(
            columns.iter().map(|item| item.action).collect::<Vec<_>>(),
            vec![
                ColumnAction::New,
                ColumnAction::Sort,
                ColumnAction::MoveCopy,
                ColumnAction::Rename,
                ColumnAction::Delete,
                ColumnAction::LargeIcons,
                ColumnAction::TitleRight,
                ColumnAction::HideTitle,
                ColumnAction::Horizontal,
                ColumnAction::Spacing,
                ColumnAction::SpecificView,
                ColumnAction::Appearance
            ]
        );
        let categories = category_items(0, 3);
        assert_eq!(categories.len(), CATEGORY_COUNT);
        assert_eq!(
            categories
                .iter()
                .map(|item| item.action)
                .collect::<Vec<_>>(),
            vec![
                CategoryAction::Left,
                CategoryAction::Right,
                CategoryAction::Delete
            ]
        );
        assert!(columns.iter().all(|item| !item.label.contains("加密")));
        assert!(categories.iter().all(|item| !item.label.contains("加密")));
    }

    #[test]
    fn column_view_is_local_and_old_records_inherit_settings() {
        let old: crate::model::ColumnRecord =
            serde_json::from_str(r#"{"id":"col_1","category_id":"cat_1","name":"原栏目"}"#)
                .unwrap();
        assert!(old.view.is_default());
        let global = AdvancedSettings::default();
        let view = ColumnView {
            large_icons: Some(true),
            hide_title: Some(true),
            horizontal: Some(false),
            spacing: Some([70; 5]),
            ..Default::default()
        };
        let local = view.settings(&global);
        assert!(local.enabled(Key::LargeIcons));
        assert!(local.enabled(Key::HideTitle));
        assert!(!local.enabled(Key::Horizontal));
        assert!(!global.enabled(Key::LargeIcons));
        assert_eq!(local.spacing, [70; 5]);
        let mut store = AppDataStore::default_store();
        store.columns[0].view = view.clone();
        let text = serde_json::to_string(&store).unwrap();
        let decoded: AppDataStore = serde_json::from_str(&text).unwrap();
        assert_eq!(decoded.columns[0].view, view);
    }

    unsafe fn mouse(hwnd: HWND, message: u32, x: i32, y: i32) {
        SendMessageW(
            hwnd,
            message,
            0,
            ((x as u16 as usize) | ((y as u16 as usize) << 16)) as isize,
        );
    }
    fn finish_hover_delay(target:HitTarget) {
        APP_STATE.with(|cell| {
            let mut guard=cell.try_borrow_mut().unwrap();let app=guard.as_mut().unwrap();
            crate::shortcut_drag::hover_at(app,target,std::time::Instant::now()+crate::shortcut_drag::HOVER_DELAY);
        });
    }
    unsafe fn confirmation_window() -> HWND {
        unsafe extern "system" fn find(hwnd: HWND, lp: LPARAM) -> i32 {
            let mut text = [0u16; 64];
            let len = GetWindowTextW(hwnd, text.as_mut_ptr(), 64);
            let title = String::from_utf16_lossy(&text[..len.max(0) as usize]);
            if title == "快速启动" {
                *(lp as *mut HWND) = hwnd;
                return 0;
            }
            1
        }
        let mut result = 0;
        EnumThreadWindows(
            windows_sys::Win32::System::Threading::GetCurrentThreadId(),
            Some(find),
            &mut result as *mut _ as isize,
        );
        result
    }
    unsafe fn drain() {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, 0, 0, 0, PM_REMOVE) != 0 {
            if msg.message == WM_QUIT {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    #[test]
    fn header_search_and_context_workflows_when_requested() {
        let Some(base) = std::env::var_os("KSTART_HEADER_UI_BASE") else {
            return;
        };
        let base = PathBuf::from(base);
        let shots = base.join("header-shots");
        std::fs::create_dir_all(&shots).unwrap();
        let mut app = crate::AppState::new(base.clone(), ActivePopupMenu::None).unwrap();
        app.user_cfg.startup_lock = false;
        app.user_cfg.enable_list = true;
        app.active_category = 0;
        while app.categories[0].groups.len() < 2 {
            app.append_column(0, "第二栏目".into());
        }
        let sample = app
            .categories
            .iter()
            .flat_map(|cat| &cat.groups)
            .flat_map(|group| &group.items)
            .next()
            .expect("回归数据需要至少一个快捷方式")
            .clone();
        for (index, group) in app.categories[0].groups.iter_mut().take(2).enumerate() {
            group.title = format!("第{}栏目", index + 1);
            group.view = ColumnView::default();
            let mut item = sample.clone();
            item.id = format!("header_search_{index}");
            item.name = format!("搜索测试 {index}");
            item.category_id = group.category_id.clone();
            item.column_id = group.id.clone();
            group.items = vec![item];
        }
        while app.categories[1].groups.len() < 2 {
            app.append_column(1, "拖动目标栏目".into());
        }
        app.categories[1].groups[1].items.clear();
        app.categories[1].active_group_index = 0;
        app.categories[0].active_group_index = 0;
        app.search_query = "搜索测试".into();
        let (w, h) = (app.user_cfg.window_width, app.user_cfg.window_height);
        let group0 = get_group_bar_rect(&app.skin_cfg, w, h, app.categories[0].groups.len(), 0, 0);
        let group1 = get_group_bar_rect(&app.skin_cfg, w, h, app.categories[0].groups.len(), 0, 1);
        let tab1 = get_category_tab_rect(&app.skin_cfg, w, h, 1);
        for (index, (x, y, _, _)) in [group0, group1].into_iter().enumerate() {
            assert_eq!(
                hit_test_main(
                    x + 10,
                    y + 10,
                    w,
                    h,
                    &app.skin_cfg,
                    &app.skin_assets,
                    &app.categories,
                    0,
                    &app.user_cfg.advanced,
                    0
                ),
                if index==0 {HitTarget::GroupSearch(index)} else {HitTarget::GroupBar(index)}
            );
        }
        app.persist_data();
        APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = Some(app));
        unsafe {
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_LISTVIEW_CLASSES | ICC_TAB_CLASSES,
            });
            let instance = GetModuleHandleW(ptr::null());
            crate::popup::register(instance);
            for (name, proc) in [
                (
                    "KStartHeaderWorkflowTest",
                    crate::main_wnd_proc as unsafe extern "system" fn(_, _, _, _) -> _,
                ),
                (crate::MODAL_CLASS_NAME, crate::modal_wnd_proc),
                (crate::NATIVE_MODAL_CLASS_NAME, crate::native_modal_wnd_proc),
            ] {
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: instance,
                    hCursor: LoadCursorW(0, IDC_ARROW),
                    lpszClassName: to_wide(name).as_ptr(),
                    ..std::mem::zeroed()
                });
            }
            let owner = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                to_wide("KStartHeaderWorkflowTest").as_ptr(),
                to_wide("栏目和分类回归").as_ptr(),
                WS_POPUP | WS_CLIPCHILDREN,
                50,
                50,
                w,
                h,
                0,
                0,
                instance,
                ptr::null(),
            );
            assert_ne!(owner, 0);
            APP_STATE
                .with(|cell| cell.try_borrow_mut().unwrap().as_mut().unwrap().main_hwnd = owner);
            ShowWindow(owner, SW_SHOWNORMAL);
            drain();
            capture(owner, &shots.join("search-buttons.png"));
            // 按用户示例：多选后从另一项开始拖动，也只移动首个选中的 MyHash64。
            let (original_items, original_settings, source_point, target_point) = APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap();
                let app = guard.as_mut().unwrap();
                let original_items = app.categories[0].groups[0].items.clone();
                let original_settings = app.user_cfg.advanced.clone();
                let template = original_items[0].clone();
                app.categories[0].groups[0].items = ["VSCode", "Obsidian", "Hoppscotch", "notepad++",
                    "PixPin", "Tabby", "meatshell", "Fiddler", "Navicat", "MyHash64", "Typora", "ProxyLane"]
                    .into_iter().map(|name| {
                        let mut item = template.clone(); item.id = name.into(); item.name = name.into(); item
                    }).collect();
                app.user_cfg.advanced.set(Key::Horizontal, "1".into());
                app.user_cfg.advanced.set(Key::LargeIcons, "0".into());
                app.user_cfg.advanced.set(Key::HideTitle, "0".into());
                app.user_cfg.advanced.spacing[0] = 140;
                app.selected_shortcuts.extend([9, 10]);
                let cells = compute_visible_shortcut_rects(&app.skin_cfg, w, h, &app.categories[0], &app.user_cfg.advanced, 0);
                let source = cells.iter().find(|cell| cell.0 == 10).unwrap();
                let target = cells.iter().find(|cell| cell.0 == 5).unwrap();
                (original_items, original_settings, (source.1 + 5, source.2 + 5), (target.1 + target.3 - 4, target.2 + 5))
            });
            mouse(owner, WM_LBUTTONDOWN, source_point.0, source_point.1);
            mouse(owner, WM_MOUSEMOVE, target_point.0, target_point.1);
            APP_STATE.with(|cell| assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().drag_source.as_ref().unwrap().name, "MyHash64"));
            capture(owner, &shots.join("insert-before-tabby.png"));
            mouse(owner, WM_LBUTTONUP, target_point.0, target_point.1);
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                let names: Vec<_> = app.categories[0].groups[0].items.iter().map(|item| item.name.as_str()).collect();
                assert_eq!(names, ["VSCode", "Obsidian", "Hoppscotch", "notepad++", "PixPin", "MyHash64",
                    "Tabby", "meatshell", "Fiddler", "Navicat", "Typora", "ProxyLane"]);
                assert!(app.dragging_shortcut.is_none());
                assert!(app.selected_shortcuts.is_empty());
                assert_eq!(app.hover_target, HitTarget::None, "松开后立即隐藏图标边框");
            });
            capture(owner, &shots.join("insert-after-release.png"));
            mouse(owner, WM_RBUTTONUP, target_point.0, target_point.1);
            APP_STATE.with(|cell| assert!(cell.try_borrow().unwrap().as_ref().unwrap().selected_shortcuts.is_empty()));
            crate::popup::dismiss(owner);
            let edit = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                guard.as_ref().unwrap().make_edit_shortcut_modal(0, 0, 5).unwrap()
            });
            crate::show_centered_modal(edit);
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                assert_eq!(app.hover_target, HitTarget::None);
                assert!(app.selected_shortcuts.is_empty());
            });
            crate::close_modal_window();
            APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap();
                let app = guard.as_mut().unwrap();
                app.categories[0].groups[0].items = original_items;
                app.user_cfg.advanced = original_settings;
                app.popup_menu = ActivePopupMenu::None;
                app.persist_data();
            });
            // 拖动悬停 1.5 秒后激活，松手前不写数据；切换后仍移动原图标。
            let (icon_x, icon_y) = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                let (_, x, y, _, _) = compute_visible_shortcut_rects(
                    &app.skin_cfg,
                    w,
                    h,
                    &app.categories[0],
                    &app.user_cfg.advanced,
                    0,
                )[0];
                (x + 4, y + 4)
            });
            let before_hover = std::fs::read(base.join("user/data.json")).unwrap();
            mouse(owner, WM_LBUTTONDOWN, icon_x, icon_y);
            mouse(owner, WM_MOUSEMOVE, group1.0 + 80, group1.1 + 10);
            APP_STATE.with(|cell|assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().categories[0].active_group_index,0));
            finish_hover_delay(HitTarget::GroupBar(1));
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                assert_eq!(app.categories[0].active_group_index, 1);
                assert_eq!(app.drag_source.as_ref().unwrap().id, "header_search_0");
            });
            capture(owner, &shots.join("drag-hover-column.png"));
            mouse(
                owner,
                WM_MOUSEMOVE,
                tab1.0 + tab1.2 / 2,
                tab1.1 + tab1.3 / 2,
            );
            APP_STATE.with(|cell|assert_eq!(cell.try_borrow().unwrap().as_ref().unwrap().active_category,0));
            finish_hover_delay(HitTarget::CategoryTab(1));
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                assert_eq!(app.active_category, 1);
                assert_eq!(app.drag_source.as_ref().unwrap().id, "header_search_0");
            });
            assert_eq!(
                std::fs::read(base.join("user/data.json")).unwrap(),
                before_hover
            );
            capture(owner, &shots.join("drag-hover-category.png"));
            let (target, blank) = APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                let cat = &app.categories[1];
                let target = get_group_bar_rect(&app.skin_cfg, w, h, cat.groups.len(), 0, 1);
                let (x, y, _, _) = app.skin_cfg.item_list_box.resolve_rect(w, h);
                (target, (x + 50, y + 90))
            });
            mouse(owner, WM_MOUSEMOVE, target.0 + 80, target.1 + 10);
            finish_hover_delay(HitTarget::GroupBar(1));
            APP_STATE.with(|cell| {
                assert_eq!(
                    cell.try_borrow().unwrap().as_ref().unwrap().categories[1].active_group_index,
                    1
                )
            });
            mouse(owner, WM_LBUTTONUP, blank.0, blank.1);
            APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap();
                let app = guard.as_mut().unwrap();
                assert!(app.categories[0].groups[0].items.is_empty());
                let destination = &app.categories[1].groups[1];
                assert_eq!(destination.items[0].id, "header_search_0");
                assert_eq!(destination.items[0].category_id, app.categories[1].id);
                assert_eq!(destination.items[0].column_id, destination.id);
                assert_eq!(
                    app.categories
                        .iter()
                        .flat_map(|cat| &cat.groups)
                        .flat_map(|group| &group.items)
                        .filter(|item| item.id == "header_search_0")
                        .count(),
                    1
                );
                assert!(app.drag_source.is_none());
                app.active_category = 0;
                app.categories[0].active_group_index = 0;
            });
            // Escape 取消拖动只结束交互，不提交悬停期间的目标变化。
            let before_cancel = std::fs::read(base.join("user/data.json")).unwrap();
            let position = APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap();
                let app = guard.as_mut().unwrap();
                app.active_category = 0;
                app.categories[0].active_group_index = 1;
                let (_, x, y, _, _) = compute_visible_shortcut_rects(
                    &app.skin_cfg,
                    w,
                    h,
                    &app.categories[0],
                    &app.user_cfg.advanced,
                    0,
                )[0];
                (x + 4, y + 4)
            });
            mouse(owner, WM_LBUTTONDOWN, position.0, position.1);
            mouse(
                owner,
                WM_MOUSEMOVE,
                tab1.0 + tab1.2 / 2,
                tab1.1 + tab1.3 / 2,
            );
            SendMessageW(
                owner,
                WM_KEYDOWN,
                windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE as usize,
                0,
            );
            APP_STATE.with(|cell| {
                let mut guard = cell.try_borrow_mut().unwrap();
                let app = guard.as_mut().unwrap();
                assert!(app.dragging_shortcut.is_none());
                assert!(app.drag_source.is_none());
                app.active_category = 0;
                app.categories[0].active_group_index = 0;
            });
            assert_eq!(
                std::fs::read(base.join("user/data.json")).unwrap(),
                before_cancel
            );
            // 对未展开栏目右键：命中本栏目，不能复用空白区或当前展开栏目的菜单。
            mouse(owner, WM_RBUTTONUP, group1.0 + 80, group1.1 + 10);
            APP_STATE.with(|cell| {
                assert!(matches!(
                    cell.try_borrow().unwrap().as_ref().unwrap().popup_menu,
                    ActivePopupMenu::ColumnMenu {
                        category: 0,
                        group: 1,
                        ..
                    }
                ))
            });
            let menu = GetCapture();
            assert!(crate::popup::is_popup_window(menu));
            capture(menu, &shots.join("column-menu.png"));
            mouse(menu, WM_LBUTTONUP, 60, 1 + 7 * 24 + 12);
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                assert_eq!(app.categories[0].groups[1].view.hide_title, Some(true));
                assert!(app.categories[0].groups[0].view.is_default());
                assert!(!app.user_cfg.advanced.enabled(Key::HideTitle));
            });
            // 未展开栏目的放大镜应打开当前栏目范围，结果不能混入其他栏目。
            mouse(owner,WM_LBUTTONDOWN,group1.0+80,group1.1+10);
            mouse(owner,WM_LBUTTONUP,group1.0+80,group1.1+10);
            let active_bar=APP_STATE.with(|cell| {
                let guard=cell.try_borrow().unwrap();let app=guard.as_ref().unwrap();
                get_group_bar_rect(&app.skin_cfg,w,h,app.categories[0].groups.len(),1,1)
            });
            mouse(owner,WM_LBUTTONDOWN,active_bar.0+10,active_bar.1+10);
            mouse(owner,WM_LBUTTONUP,active_bar.0+10,active_bar.1+10);
            let dialog =
                APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().modal_hwnd);
            assert_ne!(dialog, 0);
            assert_eq!(crate::search_dialog::criteria(dialog).1, SearchScope::Group);
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let ActiveModal::Search(search) = &guard.as_ref().unwrap().modal else {
                    panic!("应打开搜索");
                };
                assert_eq!(search.results.len(), 1);
                assert_eq!(search.results[0].name, "搜索测试 1");
            });
            capture(dialog, &shots.join("column-search.png"));
            SendMessageW(GetDlgItem(dialog, IDCANCEL), BM_CLICK, 0, 0);
            // 分类右键仅有左移、右移、删除；移动后保持当前分类的身份。
            let active = APP_STATE.with(|cell| {
                cell.try_borrow().unwrap().as_ref().unwrap().categories[0]
                    .id
                    .clone()
            });
            mouse(
                owner,
                WM_RBUTTONUP,
                tab1.0 + tab1.2 / 2,
                tab1.1 + tab1.3 / 2,
            );
            let menu = GetCapture();
            assert!(crate::popup::is_popup_window(menu));
            capture(menu, &shots.join("category-menu.png"));
            mouse(menu, WM_LBUTTONUP, 60, 12);
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                assert_eq!(app.categories[app.active_category].id, active);
            });
            let category =
                APP_STATE.with(|cell| cell.try_borrow().unwrap().as_ref().unwrap().active_category);
            enable(true);
            queue(|hwnd| {
                SendMessageW(hwnd, WM_COMMAND, IDCANCEL as usize, 0);
            });
            let original = std::fs::read(base.join("user/data.json")).unwrap();
            run_column(owner, category, 1, ColumnAction::MoveCopy);
            assert_eq!(
                std::fs::read(base.join("user/data.json")).unwrap(),
                original
            );
            let move_shot = shots.join("move-window.png");
            let copy_shot = shots.join("copy-window.png");
            queue(move |hwnd| {
                assert_eq!(GetDlgItem(hwnd, IDOK), 0, "窗口底部只保留取消");
                assert_ne!(SendMessageW(GetDlgItem(hwnd, MOVE), BM_GETCHECK, 0, 0), 0);
                capture(hwnd, &move_shot);
                SendMessageW(hwnd, WM_COMMAND, COPY as usize, 0);
                capture(hwnd, &copy_shot);
                SetTimer(hwnd, 0x4b5354, 300, None);
                mouse(GetDlgItem(hwnd, LIST), WM_LBUTTONDOWN, 30, 10);
                mouse(GetDlgItem(hwnd, LIST), WM_LBUTTONUP, 30, 10);
            });
            queue(|hwnd| {
                let confirm = confirmation_window();
                assert_ne!(confirm, 0);
                SendMessageW(confirm, WM_COMMAND, IDCANCEL as usize, 0);
                crate::dialog_tests::arm(hwnd);
            });
            queue(|hwnd| {
                // 拒绝确认后再次点击同一分类，仍应再次确认。
                crate::dialog_tests::arm(hwnd);
                mouse(GetDlgItem(hwnd, LIST), WM_LBUTTONUP, 30, 10);
            });
            let confirm_shot = shots.join("copy-confirm.png");
            queue(move |_hwnd| {
                let confirm = confirmation_window();
                assert_ne!(confirm, 0);
                capture(confirm, &confirm_shot);
                SendMessageW(confirm, WM_COMMAND, IDOK as usize, 0);
            });

            run_column(owner, category, 1, ColumnAction::MoveCopy);
            APP_STATE.with(|cell| {
                let guard = cell.try_borrow().unwrap();
                let app = guard.as_ref().unwrap();
                let original = &app.categories[category].groups[1];
                let copy = app.categories[0].groups.last().unwrap();
                assert_ne!(original.id, copy.id);
                assert_ne!(original.items[0].id, copy.items[0].id);
                assert_eq!(copy.items[0].category_id, app.categories[0].id);
                assert_eq!(copy.items[0].column_id, copy.id);
            });
            enable(false);
            crate::close_modal_window();
            crate::popup::dismiss(owner);
            DestroyWindow(owner);
            drain();
        }
        APP_STATE.with(|cell| *cell.try_borrow_mut().unwrap() = None);
    }
}
