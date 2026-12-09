//! 先校验、解压、完整备份，再逐文件原子替换；失败时按逆序恢复。
use super::{Result, UPDATER_NAME};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs,
    io::{Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    Ok(format!("{:x}", hash.finalize()))
}
pub struct Package {
    pub root: PathBuf,
    pub files: Vec<PathBuf>,
}
fn safe_parts(name: &str) -> Result<Vec<String>> {
    let name = name.replace('\\', "/");
    let parts: Vec<_> = name
        .trim_end_matches('/')
        .split('/')
        .map(str::to_string)
        .collect();
    if parts.iter().any(|p| {
        p.is_empty()
            || p == "."
            || p == ".."
            || p.ends_with(['.', ' '])
            || p.contains([':', '\0'])
            || {
                let stem = p.split('.').next().unwrap_or("").to_ascii_uppercase();
                matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                    || (stem.len() == 4
                        && (stem.starts_with("COM") || stem.starts_with("LPT"))
                        && stem.as_bytes()[3].is_ascii_digit())
            }
    }) {
        return Err(format!("更新包包含无效路径：{name}"));
    }
    Ok(parts)
}
pub fn extract_package(archive: &Path, destination: &Path, version: &str) -> Result<Package> {
    let mut zip = zip::ZipArchive::new(fs::File::open(archive).map_err(|e| e.to_string())?)
        .map_err(|e| format!("更新包不是有效的 ZIP：{e}"))?;
    if zip.len() > 100_000 {
        return Err("更新包文件数量超过限制".into());
    }
    fs::create_dir(destination).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(destination).map_err(|e| e.to_string())?;
    let expected = format!("KStart-{version}-windows-x64");
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut expanded = 0u64;
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
        let parts = safe_parts(entry.name())?;
        if parts.first() != Some(&expected) {
            return Err("更新包根目录与版本不一致".into());
        }
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err("更新包不允许符号链接".into());
        }
        if parts.len() == 1 {
            if entry.is_dir() {
                continue;
            }
            return Err("更新包根目录无效".into());
        }
        let resource = matches!(parts[1].as_str(), "skin" | "assets" | "icons");
        if !resource
            && (parts.len() != 2
                || !matches!(
                    parts[1].as_str(),
                    "kstart.exe"
                        | "kstart-updater.exe"
                        | "README.md"
                        | "LICENSE"
                        | "LICENSE.md"
                        | "LICENSE.txt"
                ))
        {
            return Err("更新包包含非发行文件，不能替换用户数据".into());
        }
        let relative: PathBuf = parts[1..].iter().collect();
        if !seen.insert(relative.to_string_lossy().to_lowercase()) {
            return Err("更新包包含重复路径".into());
        }
        let output = root.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&output).map_err(|e| e.to_string())?;
            continue;
        }
        expanded = expanded.checked_add(entry.size()).ok_or("更新包过大")?;
        if expanded > 2 * 1024 * 1024 * 1024 {
            return Err("更新包解压后超过大小限制".into());
        }
        fs::create_dir_all(output.parent().ok_or("更新文件路径无效")?)
            .map_err(|e| e.to_string())?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&output)
            .map_err(|e| e.to_string())?;
        let copied = std::io::copy(
            &mut entry.by_ref().take(2 * 1024 * 1024 * 1024 + 1),
            &mut file,
        )
        .map_err(|e| format!("更新包解压或 CRC 校验失败：{e}"))?;
        if copied != entry.size() {
            return Err("更新包文件长度不一致".into());
        }
        file.flush()
            .and_then(|_| file.sync_all())
            .map_err(|e| e.to_string())?;
        files.push(relative);
    }
    if !files.iter().any(|p| p == Path::new("kstart.exe"))
        || !files.iter().any(|p| p == Path::new(UPDATER_NAME))
    {
        return Err("更新包缺少主程序或独立升级程序".into());
    }
    files.sort();
    Ok(Package { root, files })
}
fn reject_links(root: &Path, relative: &Path) -> Result<()> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return Err("替换目标路径无效".into());
        }
        current.push(component);
        match fs::symlink_metadata(&current) {
            Ok(meta) if meta.file_attributes() & 0x400 != 0 => {
                return Err("替换目标包含链接或重解析点".into())
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}
pub fn acquire_lock(target: &Path) -> Result<fs::File> {
    // 不共享句柄，并由系统在进程退出时删除锁文件，避免异常退出遗留死锁。
    fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .access_mode(0x80000000 | 0x40000000 | 0x00010000)
        .custom_flags(0x04000000)
        .open(target.join(".kstart-update.lock"))
        .map_err(|e| format!("安装目录不可写或已有升级正在进行：{e}"))
}
fn atomic_copy(source: &Path, target: &Path) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let parent = target.parent().ok_or("替换路径无效")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let pending = parent.join(format!(
        ".kstart-update-{}-{}.tmp",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut input = fs::File::open(source).map_err(|e| e.to_string())?;
        let mut output = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&pending)
            .map_err(|e| e.to_string())?;
        std::io::copy(&mut input, &mut output)
            .and_then(|_| output.sync_all())
            .map_err(|e| e.to_string())?;
        drop(output);
        // 退出进程的映像清理、杀毒扫描可能短暂占用 EXE；保留同一临时文件有限重试。
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            match fs::rename(&pending, target) {
                Ok(()) => break Ok(()),
                Err(error)
                    if matches!(error.raw_os_error(), Some(5 | 32 | 33))
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(error) => break Err(format!("原子替换 {} 失败：{error}", target.display())),
            }
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&pending);
    }
    result
}
pub fn install_files(
    package: &Package,
    target: &Path,
    executable: &str,
    backup: &Path,
    restart: impl FnOnce() -> Result<()>,
) -> Result<()> {
    if safe_parts(executable)?.len() != 1
        || !executable.to_ascii_lowercase().ends_with(".exe")
        || executable.eq_ignore_ascii_case(UPDATER_NAME)
    {
        return Err("主程序文件名无效".into());
    }
    let target = fs::canonicalize(target).map_err(|e| e.to_string())?;
    fs::create_dir(backup).map_err(|e| e.to_string())?;
    let mut entries = Vec::new();
    // 全部备份成功前，不修改任何已安装文件。
    for relative in &package.files {
        let destination_relative = if relative == Path::new("kstart.exe") {
            PathBuf::from(executable)
        } else {
            relative.clone()
        };
        reject_links(&target, &destination_relative)?;
        let destination = target.join(&destination_relative);
        let old = destination.try_exists().map_err(|e| e.to_string())?;
        let saved = backup.join(&destination_relative);
        if old {
            fs::create_dir_all(saved.parent().ok_or("备份路径无效")?).map_err(|e| e.to_string())?;
            fs::copy(&destination, &saved).map_err(|e| format!("备份失败：{e}"))?;
        }
        entries.push((package.root.join(relative), destination, saved, old));
    }
    super::write_json(&backup.join("journal.json"), &entries)?;
    let mut changed = 0;
    let applied = (|| {
        for (source, destination, _, _) in &entries {
            atomic_copy(source, destination)
                .map_err(|error| format!("替换文件 {} 失败：{error}", destination.display()))?;
            changed += 1;
        }
        restart()
    })();
    if let Err(error) = applied {
        let mut failures = Vec::new();
        for (_, destination, saved, old) in entries[..changed].iter().rev() {
            let result = if *old {
                atomic_copy(saved, destination)
            } else {
                fs::remove_file(destination).map_err(|e| e.to_string())
            };
            if let Err(e) = result {
                failures.push(e);
            }
        }
        if failures.is_empty() {
            return Err(format!(
                "升级失败：{error}\n已恢复旧文件，备份保留于 {}",
                backup.display()
            ));
        }
        return Err(format!(
            "升级失败：{error}\n部分文件恢复失败：{}\n请从备份恢复：{}",
            failures.join("；"),
            backup.display()
        ));
    }
    Ok(())
}
