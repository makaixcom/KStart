//! 拖动时保留来源身份，悬停仅切换视图，松手才修改快捷方式归属。
use crate::{renderer::HitTarget, AppState};

pub fn update(app: &mut AppState, index: usize, x: i32, y: i32) {
    if app.drag_source.is_none() {
        // 多选仍只移动显示顺序中的首项，拖动开始后固定来源身份。
        let index = app.selected_shortcuts.iter().copied().min().unwrap_or(index);
        app.drag_source = crate::shortcut_at(app, index).cloned();
    }
    if app.drag_source.is_some() {
        app.dragging_shortcut = Some((index, x, y));
    }
}

pub const TIMER: usize = 0x4b5348;
pub const HOVER_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
#[derive(Default)]
pub struct HoverState { pending: Option<(String, std::time::Instant)> }
impl HoverState {
    fn ready(&mut self, key: Option<String>, now: std::time::Instant) -> bool {
        let Some(key)=key else { self.pending=None; return false; };
        if let Some((previous,since))=&self.pending {
            if previous==&key {
                if now.saturating_duration_since(*since)>=HOVER_DELAY {
                    self.pending=None; return true;
                }
                return false;
            }
        }
        self.pending=Some((key,now));false
    }
}
pub fn hover(app: &mut AppState, target: HitTarget) {
    hover_at(app,target,std::time::Instant::now());
}
pub(crate) fn hover_at(app: &mut AppState, target: HitTarget, now: std::time::Instant) {
    if app.dragging_shortcut.is_none() && !app.external_drag {
        app.drag_hover=HoverState::default();return;
    }
    let key=match target {
        HitTarget::CategoryTab(index) if index != app.active_category =>
            app.categories.get(index).map(|cat|format!("category:{}",cat.id)),
        HitTarget::GroupBar(index) | HitTarget::GroupSearch(index) =>
            app.categories.get(app.active_category).and_then(|cat|
                cat.groups.get(index).filter(|_|index!=cat.active_group_index)
                    .map(|group|format!("column:{}:{}",cat.id,group.id))),
        _=>None,
    };
    if !app.drag_hover.ready(key,now) { return; }
    match target {
        HitTarget::CategoryTab(index)=>app.active_category=index,
        HitTarget::GroupBar(index) | HitTarget::GroupSearch(index)=>{
            if let Some(cat)=app.categories.get_mut(app.active_category) { cat.active_group_index=index; }
        }
        _=>return,
    }
    app.selected_shortcuts.clear();
    app.advanced_window.shortcut_scroll=0;
}
pub unsafe fn sync_timer(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SetTimer,KillTimer};
    let active=crate::APP_STATE.with(|cell|cell.try_borrow().ok().and_then(|guard|
        guard.as_ref().map(|app|app.dragging_shortcut.is_some() || app.external_drag))).unwrap_or(false);
    if active { SetTimer(hwnd,TIMER,50,None); } else { KillTimer(hwnd,TIMER); }
}
pub unsafe fn tick(hwnd: windows_sys::Win32::Foundation::HWND) {
    use windows_sys::Win32::{Foundation::POINT,Graphics::Gdi::{ScreenToClient,InvalidateRect},
        UI::WindowsAndMessaging::{GetCursorPos,KillTimer}};
    let mut point=POINT{x:0,y:0};GetCursorPos(&mut point);ScreenToClient(hwnd,&mut point);
    let active=crate::APP_STATE.with(|cell| {
        let Ok(mut guard)=cell.try_borrow_mut() else{return true;};
        let Some(app)=guard.as_mut() else{return false;};
        if app.dragging_shortcut.is_none() && !app.external_drag { app.drag_hover=HoverState::default();return false; }
        let target=crate::renderer::hit_test_main(point.x,point.y,app.user_cfg.window_width,
            app.user_cfg.window_height,&app.skin_cfg,&app.skin_assets,&app.categories,
            app.active_category,&app.user_cfg.advanced,app.advanced_window.shortcut_scroll);
        hover(app,target);true
    });
    if active { InvalidateRect(hwnd,std::ptr::null(),0); } else { KillTimer(hwnd,TIMER); }
}

pub fn finish(app: &mut AppState, target: HitTarget) {
    app.drag_hover=HoverState::default();
    let Some(source) = app.drag_source.take() else {
        return;
    };
    let Some(from) = app
        .categories
        .iter()
        .position(|cat| cat.id == source.category_id)
    else {
        return;
    };
    let Some(column) = app.categories[from]
        .groups
        .iter()
        .position(|group| group.id == source.column_id)
    else {
        return;
    };
    let Some(index) = app.categories[from].groups[column]
        .items
        .iter()
        .position(|item| item.id == source.id)
    else {
        return;
    };
    let (to, group, insertion) = match target {
        HitTarget::CategoryTab(to) => {
            let Some(cat) = app.categories.get(to) else {
                return;
            };
            (to, cat.active_group_index, None)
        }
        HitTarget::GroupBar(group) | HitTarget::GroupSearch(group) => {
            (app.active_category, group, None)
        }
        HitTarget::ShortcutItem(index) => {
            let Some(cat) = app.categories.get(app.active_category) else {
                return;
            };
            (app.active_category, cat.active_group_index, Some(index))
        }
        HitTarget::ListBlank => {
            let Some(cat) = app.categories.get(app.active_category) else {
                return;
            };
            (app.active_category, cat.active_group_index, None)
        }
        _ => return,
    };
    let Some(group) = app.ensure_column(to, group) else {
        return;
    };
    if from == to && column == group {
        let items = &mut app.categories[from].groups[column].items;
        let destination = insertion.unwrap_or(items.len());
        if destination > items.len() { return; }
        // 在目标项之前插入；先移除来源后，后方目标的下标相应减一。
        let destination = destination - usize::from(index < destination);
        if destination != index {
            let item = items.remove(index);
            items.insert(destination, item);
            app.selected_shortcuts.clear();
            app.persist_data();
        }
        return;
    }
    let mut item = app.categories[from].groups[column].items.remove(index);
    let cat = &mut app.categories[to];
    let destination = &mut cat.groups[group];
    item.enter_column(&cat.id, &destination.id);
    let offset = insertion
        .unwrap_or(destination.items.len())
        .min(destination.items.len());
    destination.items.insert(offset, item);
    cat.active_group_index = group;
    app.active_category = to;
    app.selected_shortcuts.clear();
    app.advanced_window.shortcut_scroll = 0;
    app.persist_data();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn insertions_move_one_item_and_keep_other_order_when_requested() {
        let Some(base) = std::env::var_os("KSTART_DRAG_UI_BASE") else { return; };
        let base = std::path::PathBuf::from(base);
        let mut app = AppState::new(base, crate::renderer::ActivePopupMenu::None).unwrap();
        let sample = app.categories[0].groups[0].items[0].clone();
        let original: Vec<_> = ["VSCode", "Tabby", "Fiddler", "MyHash64", "ProxyLane", "dbx"]
            .into_iter().map(|name| {
                let mut item = sample.clone();
                item.id = name.into();
                item.name = name.into();
                item
            }).collect();
        for (source, target, expected) in [
            (3, HitTarget::ShortcutItem(1), vec!["VSCode", "MyHash64", "Tabby", "Fiddler", "ProxyLane", "dbx"]),
            (1, HitTarget::ShortcutItem(4), vec!["VSCode", "Fiddler", "MyHash64", "Tabby", "ProxyLane", "dbx"]),
            (1, HitTarget::ListBlank, vec!["VSCode", "Fiddler", "MyHash64", "ProxyLane", "dbx", "Tabby"]),
            (1, HitTarget::ShortcutItem(1), vec!["VSCode", "Tabby", "Fiddler", "MyHash64", "ProxyLane", "dbx"]),
        ] {
            app.categories[0].groups[0].items = original.clone();
            app.selected_shortcuts.clear();
            update(&mut app, source, 100, 100);
            app.dragging_shortcut.take();
            finish(&mut app, target);
            let names: Vec<_> = app.categories[0].groups[0].items.iter().map(|item| item.name.as_str()).collect();
            assert_eq!(names, expected);
        }
        app.categories[0].groups[0].items = original;
        app.selected_shortcuts.extend([1, 3]);
        update(&mut app, 3, 100, 100);
        assert_eq!(app.drag_source.as_ref().unwrap().id, "Tabby");
        update(&mut app, 4, 200, 100);
        assert_eq!(app.drag_source.as_ref().unwrap().id, "Tabby", "移动鼠标不得更换来源");
        app.dragging_shortcut.take();
        finish(&mut app, HitTarget::ShortcutItem(5));
        let names: Vec<_> = app.categories[0].groups[0].items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["VSCode", "Fiddler", "MyHash64", "ProxyLane", "Tabby", "dbx"]);
        let saved = crate::model::AppDataStore::load(&app.base_dir);
        assert_eq!(saved.shortcuts.iter().filter(|item| item.column_id == app.categories[0].groups[0].id).count(), 6);
    }
    #[test]
    fn hover_waits_500_ms_and_restarts_after_leaving_or_changing_target() {
        let now=std::time::Instant::now();
        let mut state=HoverState::default();
        assert!(!state.ready(Some("a".into()),now));
        assert!(!state.ready(Some("a".into()),now+std::time::Duration::from_millis(499)));
        assert!(state.ready(Some("a".into()),now+HOVER_DELAY));
        assert!(!state.ready(Some("b".into()),now+HOVER_DELAY));
        assert!(!state.ready(None,now+HOVER_DELAY));
        assert!(!state.ready(Some("b".into()),now+HOVER_DELAY));
        assert!(!state.ready(Some("c".into()),now+HOVER_DELAY));
        assert!(!state.ready(Some("c".into()),now+HOVER_DELAY+std::time::Duration::from_millis(499)));
        assert!(state.ready(Some("c".into()),now+HOVER_DELAY+HOVER_DELAY));
    }
}
