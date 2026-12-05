//! plugins 直接子目录中的独立程序发现与菜单资源。
use std::path::{Path, PathBuf};
use crate::skin_assets::{load_custom_icon_16, RgbaSurface};

pub struct Plugin {
    pub name: String,
    pub executable: PathBuf,
    pub icon: Option<RgbaSurface>,
}

pub fn scan(base: &Path) -> Vec<Plugin> {
    let Ok(entries) = std::fs::read_dir(base.join("plugins")) else { return Vec::new(); };
    let mut plugins = Vec::new();
    for entry in entries.flatten() {
        let directory = entry.path();
        if !directory.is_dir() { continue; }
        let mut filename = entry.file_name();
        filename.push(".exe");
        let executable = directory.join(filename);
        if !executable.is_file() { continue; }
        plugins.push(Plugin {
            name: entry.file_name().to_string_lossy().into_owned(),
            icon: load_custom_icon_16(&executable).map(|icon| icon.resize_to(16, 16)),
            executable,
        });
    }
    plugins.sort_by(|a, b| a.name.cmp(&b.name));
    plugins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_only_matching_executables_in_direct_subdirectories() {
        let base = std::env::temp_dir().join(format!("kstart-plugins-{}", std::process::id()));
        let root = base.join("plugins");
        std::fs::create_dir_all(&root).unwrap();
        assert!(scan(&base).is_empty());
        for name in ["乙插件", "Alpha", "不匹配", "嵌套"] {
            std::fs::create_dir_all(root.join(name)).unwrap();
        }
        std::fs::write(root.join("乙插件/乙插件.exe"), b"").unwrap();
        std::fs::write(root.join("Alpha/Alpha.exe"), b"").unwrap();
        std::fs::write(root.join("不匹配/other.exe"), b"").unwrap();
        std::fs::write(root.join("loose.exe"), b"").unwrap();
        std::fs::create_dir_all(root.join("嵌套/inner")).unwrap();
        std::fs::write(root.join("嵌套/inner/inner.exe"), b"").unwrap();
        let found = scan(&base);
        assert_eq!(found.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Alpha", "乙插件"]);
        std::fs::remove_file(root.join("Alpha/Alpha.exe")).unwrap();
        assert_eq!(scan(&base).len(), 1);
        // 测试清理目标固定在系统临时目录下。
        std::fs::remove_dir_all(&base).unwrap();
        assert!(scan(&base).is_empty());
    }
}
