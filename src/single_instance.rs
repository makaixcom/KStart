//! 以规范化的可执行文件路径区分同一 Windows 会话中的实例。
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    os::windows::ffi::OsStrExt,
    ptr,
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowExW, GetPropW, GetWindowThreadProcessId, PostMessageW,
        RemovePropW, SetPropW, WM_APP,
    },
};

pub const MAIN_CLASS: &str = "KStartKStart5WindowClass";
pub const WM_ACTIVATE_EXISTING: u32 = WM_APP + 75;
static WINDOW_PROPERTY: OnceLock<Vec<u16>> = OnceLock::new();

pub struct Instance {
    mutex: HANDLE,
    owns_mutex: bool,
}

impl Instance {
    /// 返回 None 表示激活请求已转交给同一路径的实例。
    pub fn acquire() -> io::Result<Option<Self>> {
        let executable = fs::canonicalize(env::current_exe()?)?;
        let mut digest = Sha256::new();
        for unit in executable.as_os_str().encode_wide() {
            digest.update(unit.to_le_bytes());
        }
        let name = format!("KStart.Instance.{:x}", digest.finalize());
        let property = WINDOW_PROPERTY.get_or_init(|| crate::to_wide(&name));
        let mutex_name = crate::to_wide(&format!(r"Local\{name}"));
        let mutex = unsafe { CreateMutexW(ptr::null(), 0, mutex_name.as_ptr()) };
        if mutex == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut instance = Self {
            mutex,
            owns_mutex: false,
        };
        let class = crate::to_wide(MAIN_CLASS);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            // 主窗口可能尚在初始化。若原实例先退出，由一个等待者接管。
            match unsafe { WaitForSingleObject(mutex, 25) } {
                WAIT_OBJECT_0 | WAIT_ABANDONED => {
                    instance.owns_mutex = true;
                    return Ok(Some(instance));
                }
                WAIT_TIMEOUT => {}
                _ => return Err(io::Error::last_os_error()),
            }
            if unsafe { notify_existing(&class, property) } {
                return Ok(None);
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "同一路径的实例尚未响应",
                ));
            }
        }
    }

    pub unsafe fn publish(&self, hwnd: HWND) -> io::Result<()> {
        let property = WINDOW_PROPERTY.get().unwrap();
        if SetPropW(hwnd, property.as_ptr(), 1) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            if self.owns_mutex {
                ReleaseMutex(self.mutex);
            }
            CloseHandle(self.mutex);
        }
    }
}

pub unsafe fn unpublish(hwnd: HWND) {
    if let Some(property) = WINDOW_PROPERTY.get() {
        RemovePropW(hwnd, property.as_ptr());
    }
}

unsafe fn notify_existing(class: &[u16], property: &[u16]) -> bool {
    let mut hwnd = 0;
    loop {
        hwnd = FindWindowExW(0, hwnd, class.as_ptr(), ptr::null());
        if hwnd == 0 {
            return false;
        }
        if GetPropW(hwnd, property.as_ptr()) != 0 {
            let mut pid = 0;
            if GetWindowThreadProcessId(hwnd, &mut pid) != 0 {
                AllowSetForegroundWindow(pid);
                return PostMessageW(hwnd, WM_ACTIVATE_EXISTING, 0, 0) != 0;
            }
        }
    }
}
