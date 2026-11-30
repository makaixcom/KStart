//! OLE 文件拖放：拖动期间参与悬停切换，落下后复用现有文件导入逻辑。
use std::{cell::Cell, path::PathBuf, ptr};
use windows::core::{implement,Ref,Result};
use windows::Win32::{
    Foundation::{HWND as WinHwnd,POINTL},
    System::{Com::{IDataObject,FORMATETC,DVASPECT_CONTENT,TYMED_HGLOBAL},
        Ole::{IDropTarget,IDropTarget_Impl,DROPEFFECT,DROPEFFECT_COPY,DROPEFFECT_LINK,DROPEFFECT_NONE,
            OleInitialize,OleUninitialize,RegisterDragDrop,RevokeDragDrop,ReleaseStgMedium},
        SystemServices::MODIFIERKEYS_FLAGS},
};
use windows_sys::Win32::{Foundation::{HWND,POINT},Graphics::Gdi::{ScreenToClient,InvalidateRect},
    UI::{Shell::DragQueryFileW,WindowsAndMessaging::KillTimer}};
use crate::{APP_STATE,renderer::hit_test_main,shortcut_drag};

fn file_format() -> FORMATETC {
    FORMATETC { cfFormat:15, dwAspect:DVASPECT_CONTENT.0, lindex:-1,
        tymed:TYMED_HGLOBAL.0 as u32, ..Default::default() }
}
#[implement(IDropTarget)]
struct FileTarget { hwnd: HWND, accepts: Cell<bool> }
impl FileTarget {
    fn over(&self, pt:&POINTL, effect:*mut DROPEFFECT) {
        unsafe {
            let mut point=POINT{x:pt.x,y:pt.y};ScreenToClient(self.hwnd,&mut point);
            let allowed=APP_STATE.with(|cell| {
                let Ok(mut guard)=cell.try_borrow_mut() else{return false;};
                let Some(app)=guard.as_mut() else{return false;};
                if app.user_cfg.startup_lock || !self.accepts.get() { return false; }
                app.external_drag=true;
                let target=hit_test_main(point.x,point.y,app.user_cfg.window_width,
                    app.user_cfg.window_height,&app.skin_cfg,&app.skin_assets,&app.categories,
                    app.active_category,&app.user_cfg.advanced,app.advanced_window.shortcut_scroll);
                shortcut_drag::hover(app,target);
                true
            });
            if !effect.is_null() {
                let offered=(*effect).0;
                *effect=if !allowed {DROPEFFECT_NONE}
                    else if offered & DROPEFFECT_LINK.0 != 0 {DROPEFFECT_LINK}
                    else if offered & DROPEFFECT_COPY.0 != 0 {DROPEFFECT_COPY}
                    else {DROPEFFECT_NONE};
            }
            shortcut_drag::sync_timer(self.hwnd);
            InvalidateRect(self.hwnd,ptr::null(),0);
        }
    }
    fn leave(&self) {
        APP_STATE.with(|cell| {
            if let Ok(mut guard)=cell.try_borrow_mut() {
                if let Some(app)=guard.as_mut() {app.external_drag=false;app.drag_hover=Default::default();}
            }
        });
        unsafe { KillTimer(self.hwnd,shortcut_drag::TIMER); }
    }
}
#[allow(non_snake_case)]
impl IDropTarget_Impl for FileTarget_Impl {
    fn DragEnter(&self,data:Ref<IDataObject>,_:MODIFIERKEYS_FLAGS,pt:&POINTL,effect:*mut DROPEFFECT)->Result<()> {
        self.accepts.set(data.as_ref().is_some_and(|data|unsafe{data.QueryGetData(&file_format()).is_ok()}));
        self.over(pt,effect);Ok(())
    }
    fn DragOver(&self,_:MODIFIERKEYS_FLAGS,pt:&POINTL,effect:*mut DROPEFFECT)->Result<()> {
        self.over(pt,effect);Ok(())
    }
    fn DragLeave(&self)->Result<()> {self.leave();Ok(())}
    fn Drop(&self,data:Ref<IDataObject>,_:MODIFIERKEYS_FLAGS,pt:&POINTL,effect:*mut DROPEFFECT)->Result<()> {
        self.over(pt,effect);
        let paths=if self.accepts.get() {
            data.as_ref().and_then(|data|unsafe{read_paths(data).ok()}).unwrap_or_default()
        } else {Vec::new()};
        self.leave();
        if paths.is_empty() {
            unsafe {if !effect.is_null(){*effect=DROPEFFECT_NONE;}}
        } else {
            let mut point=POINT{x:pt.x,y:pt.y};
            unsafe{ScreenToClient(self.hwnd,&mut point);}
            crate::import_dropped_paths(self.hwnd,point,paths);
        }
        Ok(())
    }
}
unsafe fn read_paths(data:&IDataObject)->Result<Vec<PathBuf>> {
    let mut medium=data.GetData(&file_format())?;
    let drop=medium.u.hGlobal.0 as isize;
    let mut paths=Vec::new();
    for index in 0..DragQueryFileW(drop,u32::MAX,ptr::null_mut(),0) {
        let count=DragQueryFileW(drop,index,ptr::null_mut(),0);
        let mut text=vec![0u16;count as usize+1];
        let len=DragQueryFileW(drop,index,text.as_mut_ptr(),count+1);
        if len>0 {paths.push(PathBuf::from(String::from_utf16_lossy(&text[..len as usize])));}
    }
    // OLE 拥有 HDROP，必须释放 STGMEDIUM，不能调用 DragFinish。
    ReleaseStgMedium(&mut medium);
    Ok(paths)
}
pub struct Registration { hwnd:HWND, _target:IDropTarget }
impl Drop for Registration {
    fn drop(&mut self) {unsafe {let _=RevokeDragDrop(WinHwnd(self.hwnd as *mut _));OleUninitialize();}}
}
pub unsafe fn register(hwnd:HWND)->Option<Registration> {
    OleInitialize(None).ok()?;
    let target:IDropTarget=FileTarget{hwnd,accepts:Cell::new(false)}.into();
    if let Err(error)=RegisterDragDrop(WinHwnd(hwnd as *mut _),&target) {
        eprintln!("注册外部拖放失败：{error}");
        OleUninitialize();return None;
    }
    Some(Registration{hwnd,_target:target})
}

pub unsafe fn revoke(hwnd:HWND) { let _=RevokeDragDrop(WinHwnd(hwnd as *mut _)); }
