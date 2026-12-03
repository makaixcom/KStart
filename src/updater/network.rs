//! WinHTTP 流式下载。使用系统代理和证书校验，HTTPS 重定向禁止降级。
use super::{wide, Result};
use std::{
    ffi::c_void,
    io::Write,
    ptr,
    time::{Duration, Instant},
};
use windows_sys::Win32::Networking::WinHttp::*;
struct Handle(*mut c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
fn handle(raw: *mut c_void) -> Result<Handle> {
    if raw.is_null() {
        Err(format!("网络连接失败：{}", std::io::Error::last_os_error()))
    } else {
        Ok(Handle(raw))
    }
}
fn ok(value: i32, context: &str) -> Result<()> {
    if value == 0 {
        Err(format!("{context}：{}", std::io::Error::last_os_error()))
    } else {
        Ok(())
    }
}
pub fn download(
    url: &str,
    output: &mut impl Write,
    limit: u64,
    mut progress: impl FnMut(u64, Option<u64>) -> Result<()>,
) -> Result<()> {
    if !url.starts_with("https://") {
        return Err("升级下载必须使用 HTTPS".into());
    }
    unsafe {
        let address = wide(url);
        let mut parts: URL_COMPONENTS = std::mem::zeroed();
        parts.dwStructSize = std::mem::size_of::<URL_COMPONENTS>() as u32;
        parts.dwHostNameLength = u32::MAX;
        parts.dwUrlPathLength = u32::MAX;
        parts.dwExtraInfoLength = u32::MAX;
        ok(
            WinHttpCrackUrl(address.as_ptr(), 0, 0, &mut parts),
            "下载地址无效",
        )?;
        let host = String::from_utf16_lossy(std::slice::from_raw_parts(
            parts.lpszHostName,
            parts.dwHostNameLength as usize,
        ));
        let mut path = String::from_utf16_lossy(std::slice::from_raw_parts(
            parts.lpszUrlPath,
            parts.dwUrlPathLength as usize,
        ));
        if parts.dwExtraInfoLength > 0 {
            path.push_str(&String::from_utf16_lossy(std::slice::from_raw_parts(
                parts.lpszExtraInfo,
                parts.dwExtraInfoLength as usize,
            )));
        }
        let session = handle(WinHttpOpen(
            wide("KStart Updater").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            ptr::null(),
            ptr::null(),
            0,
        ))?;
        ok(
            WinHttpSetTimeouts(session.0, 10000, 10000, 30000, 30000),
            "设置网络超时失败",
        )?;
        let server = handle(WinHttpConnect(
            session.0,
            wide(&host).as_ptr(),
            parts.nPort,
            0,
        ))?;
        let request = handle(WinHttpOpenRequest(
            server.0,
            wide("GET").as_ptr(),
            wide(&path).as_ptr(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        ok(
            WinHttpSetOption(
                request.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&policy as *const u32).cast(),
                4,
            ),
            "设置 HTTPS 重定向失败",
        )?;
        ok(
            WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null(), 0, 0, 0),
            "发送升级下载请求失败",
        )?;
        ok(
            WinHttpReceiveResponse(request.0, ptr::null_mut()),
            "接收升级下载响应失败",
        )?;
        let mut status = 0u32;
        let mut size = 4u32;
        ok(
            WinHttpQueryHeaders(
                request.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                ptr::null(),
                (&mut status as *mut u32).cast(),
                &mut size,
                ptr::null_mut(),
            ),
            "读取 HTTP 状态失败",
        )?;
        if status == 404 {
            return Err(
                "最新正式 Release 尚未提供所需的升级文件（HTTP 404），请到 Release 页面手动下载。"
                    .into(),
            );
        }
        if status != 200 {
            return Err(format!("升级下载失败：HTTP {status}"));
        }
        let mut length = 0u32;
        size = 4;
        let total = (WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            ptr::null(),
            (&mut length as *mut u32).cast(),
            &mut size,
            ptr::null_mut(),
        ) != 0)
            .then_some(length as u64);
        if total.is_some_and(|n| n > limit) {
            return Err("升级文件超过允许大小".into());
        }
        let started = Instant::now();
        let mut received = 0u64;
        let mut buffer = [0u8; 65536];
        progress(0, total)?;
        loop {
            let mut count = 0;
            ok(
                WinHttpReadData(
                    request.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut count,
                ),
                "读取升级文件失败",
            )?;
            if count == 0 {
                break;
            }
            received += count as u64;
            if received > limit || started.elapsed() > Duration::from_secs(600) {
                return Err("升级下载超过大小或时间限制".into());
            }
            output
                .write_all(&buffer[..count as usize])
                .map_err(|e| format!("保存升级文件失败：{e}"))?;
            progress(received, total)?;
        }
        if total.is_some_and(|n| n != received) {
            return Err("升级文件下载不完整".into());
        }
        Ok(())
    }
}
