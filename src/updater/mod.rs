//! 升级元数据、进程间协议及文件替换。运行时不调用命令解释器。
mod install;
mod network;
mod process;
pub use install::{extract_package, install_files, sha256_file};
pub use process::{execute_job, launch, PreparedUpdate};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const METADATA_URL: &str =
    "https://github.com/makaixcom/KStart/releases/latest/download/version.json";
// 仅用于兼容旧发行包和移除安装目录中的历史升级器。
pub const UPDATER_NAME: &str = "kstart-updater.exe";
pub const PROTOCOL_VERSION: u32 = 1;
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Release {
    pub version: String,
    pub notes: String,
    pub download_url: String,
    pub sha256: String,
    pub release_url: String,
}
pub fn version(value: &str) -> Option<[u64; 3]> {
    let parts: Vec<_> = value
        .strip_prefix('v')
        .unwrap_or(value)
        .split('.')
        .collect();
    if parts.len() != 3
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()))
    {
        return None;
    }
    Some([
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ])
}
pub fn parse_metadata(text: &str) -> Result<Release> {
    let release: Release = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("version.json 格式或字段错误：{e}"))?;
    release.validate()?;
    Ok(release)
}
impl Release {
    pub fn validate(&self) -> Result<()> {
        if version(&self.version).is_none() {
            return Err("version.json 的 version 必须是三段数字版本（兼容历史 v 前缀）".into());
        }
        if self.notes.trim().is_empty() {
            return Err("version.json 缺少有效的升级描述 notes".into());
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err("version.json 的 sha256 必须是 64 位十六进制值".into());
        }
        let base = "https://github.com/makaixcom/KStart/releases";
        if self.release_url != format!("{base}/tag/{}", self.version)
            || self.download_url
                != format!(
                    "{base}/download/{0}/KStart-{0}-windows-x64.zip",
                    self.version
                )
        {
            return Err(
                "version.json 的下载地址或 Release 地址与版本不一致，或不属于 KStart 仓库".into(),
            );
        }
        Ok(())
    }
}
pub fn check() -> Result<Release> {
    let mut bytes = Vec::new();
    network::download(METADATA_URL, &mut bytes, 4 * 1024 * 1024, |_, _| Ok(()))?;
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| "version.json 不是有效的 UTF-8 文件".to_string())?;
    parse_metadata(text)
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Phase {
    Downloading,
    Verifying,
    Extracting,
    Ready,
    Installing,
    Complete,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Status {
    pub phase: Phase,
    pub message: String,
    pub downloaded: u64,
    pub total: Option<u64>,
}
impl Status {
    pub fn new(phase: Phase, message: impl Into<String>) -> Self {
        Self {
            phase,
            message: message.into(),
            downloaded: 0,
            total: None,
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct Job {
    pub protocol_version: u32,
    pub release: Release,
    pub target: PathBuf,
    pub executable: String,
    pub working_directory: PathBuf,
    pub parent_pid: u32,
    pub quiet: bool,
}
pub fn write_json(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let temp = path.with_extension("writing");
    let mut file = fs::File::create(&temp).map_err(|e| e.to_string())?;
    use std::io::Write;
    file.write_all(&bytes)
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    drop(file);
    fs::rename(&temp, path).map_err(|e| e.to_string())
}
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

#[cfg(test)]
mod tests;
