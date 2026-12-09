//! 独立升级进程握手：准备完成后才请求主程序退出，持有真实进程句柄等待退出。
use super::{
    install, network, read_json, write_json, Job, Phase, Release, Result, Status, UPDATER_NAME,
};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::{
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
            TH32CS_SNAPPROCESS,
        },
        Threading::{OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject},
    },
};

pub struct PreparedUpdate {
    directory: PathBuf,
    child: Child,
    committed: bool,
}
impl PreparedUpdate {
    pub fn commit(mut self) -> Result<()> {
        if self.child.try_wait().map_err(|e| e.to_string())?.is_some() {
            return Err("独立升级程序已提前退出".into());
        }
        fs::write(self.directory.join("proceed"), b"install").map_err(|e| e.to_string())?;
        self.committed = true;
        Ok(())
    }
}
impl Drop for PreparedUpdate {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::write(self.directory.join("cancel"), b"cancel");
        }
    }
}
pub fn launch(
    release: &Release,
    quiet: bool,
    mut notify: impl FnMut(Status),
) -> Result<PreparedUpdate> {
    release.validate()?;
    let executable = fs::canonicalize(std::env::current_exe().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let target = executable
        .parent()
        .ok_or("找不到程序安装目录")?
        .to_path_buf();
    ensure_no_other_instances(&executable, std::process::id())?;
    let updater = target.join(UPDATER_NAME);
    if !updater.is_file() {
        return Err("安装目录缺少 kstart-updater.exe，请完整解压新版发行包后重试。".into());
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let directory =
        std::env::temp_dir().join(format!("kstart-update-{}-{stamp}", std::process::id()));
    fs::create_dir(&directory).map_err(|e| e.to_string())?;
    let directory = fs::canonicalize(directory).map_err(|e| e.to_string())?;
    fs::copy(updater, directory.join(UPDATER_NAME))
        .map_err(|e| format!("准备独立升级程序失败：{e}"))?;
    let job = Job {
        protocol_version: super::PROTOCOL_VERSION,
        release: release.clone(),
        target,
        executable: executable
            .file_name()
            .ok_or("主程序文件名无效")?
            .to_string_lossy()
            .into_owned(),
        working_directory: std::env::current_dir().map_err(|e| e.to_string())?,
        parent_pid: std::process::id(),
        quiet,
    };
    write_json(&directory.join("job.json"), &job)?;
    let child = Command::new(directory.join(UPDATER_NAME))
        .arg("--job")
        .arg(&directory)
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|e| format!("启动独立升级程序失败：{e}"))?;
    let mut session = PreparedUpdate {
        directory,
        child,
        committed: false,
    };
    let start = Instant::now();
    let mut previous = String::new();
    loop {
        if let Ok(status) = read_json::<Status>(&session.directory.join("status.json")) {
            let ready = matches!(status.phase, Phase::Ready);
            let failed = matches!(status.phase, Phase::Failed);
            if failed {
                return Err(status.message);
            }
            if previous != status.message {
                previous = status.message.clone();
                notify(status);
            }
            if ready {
                return Ok(session);
            }
        }
        if session
            .child
            .try_wait()
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Err(format!(
                "独立升级程序提前退出，请查看 {}",
                session.directory.join("error.log").display()
            ));
        }
        if start.elapsed() > Duration::from_secs(720) {
            return Err("等待升级准备超时，程序保持原样".into());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
struct Parent(HANDLE);
impl Drop for Parent {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}
impl Parent {
    fn open(pid: u32) -> Result<Self> {
        let handle = unsafe { OpenProcess(0x00100000, 0, pid) };
        if handle == 0 {
            Err(format!(
                "无法等待主程序退出：{}",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(Self(handle))
        }
    }
    fn exited(&self, timeout: u32) -> Result<bool> {
        match unsafe { WaitForSingleObject(self.0, timeout) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err("等待主程序进程失败".into()),
        }
    }
}
// 不能只等发起升级的 PID：同一路径的其他实例也会占用 Windows 映像。
fn ensure_no_other_instances(executable: &Path, ignored_pid: u32) -> Result<()> {
    let expected = fs::canonicalize(executable).map_err(|e| e.to_string())?;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == -1 {
            return Err(format!(
                "检查程序占用失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let snapshot = Parent(snapshot);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Process32FirstW(snapshot.0, &mut entry);
        while found != 0 {
            if entry.th32ProcessID != ignored_pid {
                let handle = OpenProcess(0x1000, 0, entry.th32ProcessID);
                if handle != 0 {
                    let process = Parent(handle);
                    let mut path = vec![0u16; 32768];
                    let mut length = path.len() as u32;
                    if QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut length) != 0
                    {
                        let path =
                            PathBuf::from(String::from_utf16_lossy(&path[..length as usize]));
                        if fs::canonicalize(path).is_ok_and(|path| {
                            path.to_string_lossy()
                                .eq_ignore_ascii_case(&expected.to_string_lossy())
                        }) {
                            return Err(format!("同一安装目录还有 KStart 实例正在运行（PID {}）。请退出其他实例后重试升级。", entry.th32ProcessID));
                        }
                    }
                }
            }
            found = Process32NextW(snapshot.0, &mut entry);
        }
    }
    Ok(())
}
pub fn execute_job(directory: &Path) -> Result<()> {
    let directory = fs::canonicalize(directory).map_err(|e| e.to_string())?;
    let status_path = directory.join("status.json");
    let job: Job = match read_json(&directory.join("job.json")) {
        Ok(job) => job,
        Err(error) => {
            let message = format!("升级任务格式错误：{error}");
            let _ = write_json(&status_path, &Status::new(Phase::Failed, &message));
            let _ = fs::write(directory.join("error.log"), &message);
            return Err(message);
        }
    };
    let report = |phase, message| write_json(&status_path, &Status::new(phase, message));
    let result: Result<()> = (|| {
        if job.protocol_version != super::PROTOCOL_VERSION {
            return Err("主程序与升级程序的协议版本不一致，请完整解压发行包。".into());
        }
        job.release.validate()?;
        let parent = Parent::open(job.parent_pid)?;
        let target = fs::canonicalize(&job.target).map_err(|e| e.to_string())?;
        let _lock = install::acquire_lock(&target)?;
        let archive = directory.join("update.zip");
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&archive)
            .map_err(|e| e.to_string())?;
        let mut last = Instant::now() - Duration::from_secs(1);
        network::download(
            &job.release.download_url,
            &mut output,
            512 * 1024 * 1024,
            |received, total| {
                if directory.join("cancel").exists() || parent.exited(0)? {
                    return Err("主程序已退出或取消升级，未替换文件".into());
                }
                if last.elapsed() >= Duration::from_millis(100) || total == Some(received) {
                    let message = if let Some(total) = total {
                        format!(
                            "正在下载更新：{:.1} / {:.1} MB",
                            received as f64 / 1048576.0,
                            total as f64 / 1048576.0
                        )
                    } else {
                        format!("正在下载更新：{:.1} MB", received as f64 / 1048576.0)
                    };
                    write_json(
                        &status_path,
                        &Status {
                            phase: Phase::Downloading,
                            message,
                            downloaded: received,
                            total,
                        },
                    )?;
                    last = Instant::now();
                }
                Ok(())
            },
        )?;
        output.sync_all().map_err(|e| e.to_string())?;
        drop(output);
        report(Phase::Verifying, "正在校验 SHA256，确保更新包完整。")?;
        if !install::sha256_file(&archive)?.eq_ignore_ascii_case(&job.release.sha256) {
            return Err("更新包 SHA256 校验失败，未替换任何文件".into());
        }
        report(Phase::Extracting, "正在解压并检查更新文件。")?;
        let package =
            install::extract_package(&archive, &directory.join("unpack"), &job.release.version)?;
        ensure_no_other_instances(&target.join(&job.executable), job.parent_pid)?;
        report(Phase::Ready, "更新已准备好，正在等待 KStart 退出。")?;
        let waiting = Instant::now();
        while !directory.join("proceed").exists() {
            if directory.join("cancel").exists() || parent.exited(0)? {
                return Err("升级尚未确认，程序文件保持原样".into());
            }
            if waiting.elapsed() > Duration::from_secs(120) {
                return Err("等待升级确认超时，程序文件保持原样".into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !parent.exited(120_000)? {
            return Err("等待主程序退出超时，未替换文件".into());
        }
        // 等待已完成，安装前释放不再使用的进程句柄。
        drop(parent);
        ensure_no_other_instances(&target.join(&job.executable), job.parent_pid)?;
        report(Phase::Installing, "正在安装更新并重启 KStart。")?;
        install::install_files(
            &package,
            &target,
            &job.executable,
            &directory.join("backup"),
            || {
                Command::new(target.join(&job.executable))
                    .current_dir(&job.working_directory)
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| format!("重启 KStart 失败：{e}"))
            },
        )?;
        report(Phase::Complete, "升级已完成。")?;
        // 只清理本次任务自己创建的解压目录，保留旧文件、任务记录和诊断日志。
        if package.root.parent() == Some(directory.as_path()) {
            let _ = fs::remove_dir_all(&package.root);
        }
        let _ = fs::remove_file(&archive);
        Ok(())
    })();
    if let Err(error) = &result {
        let _ = fs::write(directory.join("error.log"), error);
        let _ = report(Phase::Failed, error.as_str());
        // 主程序退出前由原升级窗口展示错误；退出后由独立进程负责报告。
        if !job.quiet
            && Parent::open(job.parent_pid)
                .and_then(|p| p.exited(0))
                .unwrap_or(true)
        {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                    0,
                    super::wide(error).as_ptr(),
                    super::wide("KStart 升级失败").as_ptr(),
                    0x10,
                );
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn exited_parent_image_can_be_replaced_after_closing_process_handle() {
        use std::{fs, os::windows::process::CommandExt, process::Command};
        let root = std::env::temp_dir().join(format!("kstart-parent-image-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let executable = root.join("parent.exe");
        fs::copy(
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32/cmd.exe"),
            &executable,
        )
        .unwrap();
        let mut child = Command::new(&executable)
            .args(["/c", "exit 0"])
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let parent = super::Parent::open(child.id()).unwrap();
        assert!(parent.exited(5000).unwrap());
        child.wait().unwrap();
        drop(child);
        let pending = root.join("replacement.tmp");
        fs::write(&pending, b"replacement").unwrap();
        drop(parent);
        fs::rename(&pending, &executable).unwrap();
        assert_eq!(fs::read(&executable).unwrap(), b"replacement");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn another_instance_of_same_image_is_detected_until_exit() {
        use std::{fs, os::windows::process::CommandExt, process::Command};
        let root =
            std::env::temp_dir().join(format!("kstart-multiple-images-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let executable = root.join("instance.exe");
        fs::copy(
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32/cmd.exe"),
            &executable,
        )
        .unwrap();
        let mut child = Command::new(&executable)
            .args(["/c", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .creation_flags(0x08000000)
            .spawn()
            .unwrap();
        let result = super::ensure_no_other_instances(&executable, std::process::id());
        let ignored = super::ensure_no_other_instances(&executable, child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        drop(child);
        assert!(result.unwrap_err().contains("还有 KStart 实例"));
        ignored.unwrap();
        super::ensure_no_other_instances(&executable, std::process::id()).unwrap();
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn parent_handle_tracks_the_live_process() {
        let parent = super::Parent::open(std::process::id()).unwrap();
        assert!(!parent.exited(0).unwrap());
    }
}
