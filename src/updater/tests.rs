use super::*;
use std::{fs, io::Write, path::PathBuf};
use zip::{write::SimpleFileOptions, CompressionMethod};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "kstart-native-update-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
    fn archive(&self, files: &[(&str, &[u8])]) -> PathBuf {
        let path = self.0.join("fixture.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for (name, data) in files {
            zip.start_file(
                *name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
        path
    }
    fn package(&self) -> install::Package {
        let zip = self.archive(&[
            ("KStart-9.0.0-windows-x64/kstart.exe", b"new-program"),
            (
                "KStart-9.0.0-windows-x64/assets/中文 资源.txt",
                b"new-resource",
            ),
        ]);
        extract_package(&zip, &self.0.join("unpack"), "9.0.0").unwrap()
    }
    fn target(&self) -> PathBuf {
        let target = self.0.join("安装 目录");
        fs::create_dir_all(target.join("user")).unwrap();
        fs::write(target.join("kstart.exe"), b"old-program").unwrap();
        fs::write(target.join(UPDATER_NAME), b"old-updater").unwrap();
        fs::write(target.join("user/config.ini"), b"keep-settings").unwrap();
        target
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let root = fs::canonicalize(std::env::temp_dir()).unwrap();
        assert!(self.0.starts_with(&root) && self.0 != root);
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn replaces_program_and_resources_without_backup_preserves_user_data() {
    let fixture = Fixture::new();
    let package = fixture.package();
    let target = fixture.target();
    install_files(&package, &target, "kstart.exe", || Ok(())).unwrap();
    assert_eq!(fs::read(target.join("kstart.exe")).unwrap(), b"new-program");
    assert!(!target.join(UPDATER_NAME).exists());
    assert_eq!(
        fs::read(target.join("assets/中文 资源.txt")).unwrap(),
        b"new-resource"
    );
    assert_eq!(
        fs::read(target.join("user/config.ini")).unwrap(),
        b"keep-settings"
    );
    assert!(!fixture.0.join("backup").exists());
}
#[test]
fn legacy_package_updater_is_not_installed() {
    let fixture = Fixture::new();
    let archive = fixture.archive(&[
        ("KStart-9.0.0-windows-x64/kstart.exe", b"new-program"),
        (
            "KStart-9.0.0-windows-x64/kstart-updater.exe",
            b"legacy-updater",
        ),
    ]);
    let package = extract_package(&archive, &fixture.0.join("unpack"), "9.0.0").unwrap();
    let target = fixture.target();
    install_files(&package, &target, "kstart.exe", || Ok(())).unwrap();
    assert!(!target.join(UPDATER_NAME).exists());
    assert_eq!(fs::read(target.join("kstart.exe")).unwrap(), b"new-program");
}

#[test]
fn restart_failure_leaves_updated_files_without_rollback() {
    let fixture = Fixture::new();
    let package = fixture.package();
    let target = fixture.target();
    let error = install_files(&package, &target, "kstart.exe", || {
        Err("模拟重启失败".into())
    })
    .unwrap_err();
    assert!(error.contains("模拟重启失败"));
    assert_eq!(fs::read(target.join("kstart.exe")).unwrap(), b"new-program");
    assert!(!target.join(UPDATER_NAME).exists());
    assert_eq!(
        fs::read(target.join("assets/中文 资源.txt")).unwrap(),
        b"new-resource"
    );
    assert!(!fixture.0.join("backup").exists());
    assert_eq!(
        fs::read(target.join("user/config.ini")).unwrap(),
        b"keep-settings"
    );
}
#[test]
fn locked_file_stops_install_without_reverting_previous_replacements() {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = Fixture::new();
    let package = fixture.package();
    let target = fixture.target();
    // 栏目资源先被替换，主程序持续占用时停止；已替换的文件保持新版。
    let _lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(target.join("kstart.exe"))
        .unwrap();
    let result = install_files(&package, &target, "kstart.exe", || {
        panic!("文件占用时不应重启")
    });
    assert!(result.is_err());
    assert_eq!(fs::read(target.join("kstart.exe")).unwrap(), b"old-program");
    assert_eq!(fs::read(target.join(UPDATER_NAME)).unwrap(), b"old-updater");
    assert_eq!(
        fs::read(target.join("assets/中文 资源.txt")).unwrap(),
        b"new-resource"
    );
    assert!(!fixture.0.join("backup").exists());
}

#[test]
fn temporary_executable_lock_is_retried_until_released() {
    use std::os::windows::fs::OpenOptionsExt;
    let fixture = Fixture::new();
    let package = fixture.package();
    let target = fixture.target();
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(target.join("kstart.exe"))
        .unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(250));
        drop(lock);
    });
    install_files(&package, &target, "kstart.exe", || Ok(())).unwrap();
    release.join().unwrap();
    assert_eq!(fs::read(target.join("kstart.exe")).unwrap(), b"new-program");
}
#[test]
fn rejects_traversal_user_data_duplicates_and_wrong_version() {
    for name in [
        "../escape.exe",
        "KStart-9.0.0-windows-x64/../escape.exe",
        "KStart-9.0.0-windows-x64/user/config.ini",
        "KStart-9.0.0-windows-x64/assets/C:/evil",
        "KStart-9.0.0-windows-x64/assets/NUL.txt",
        "KStart-9.0.0-windows-x64/assets/trailing.",
        "KStart-8.0.0-windows-x64/kstart.exe",
    ] {
        let fixture = Fixture::new();
        let archive = fixture.archive(&[(name, b"evil")]);
        assert!(
            extract_package(&archive, &fixture.0.join("out"), "9.0.0").is_err(),
            "{name}"
        );
        assert!(!fixture.0.join("escape.exe").exists());
    }
    let fixture = Fixture::new();
    let archive = fixture.archive(&[
        ("KStart-9.0.0-windows-x64/kstart.exe", b"one"),
        ("KStart-9.0.0-windows-x64/KSTART.EXE", b"two"),
    ]);
    assert!(extract_package(&archive, &fixture.0.join("out"), "9.0.0").is_err());
}
#[test]
fn checksum_known_value_and_corruption() {
    let fixture = Fixture::new();
    let path = fixture.0.join("hash");
    fs::write(&path, b"abc").unwrap();
    let expected = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    assert_eq!(sha256_file(&path).unwrap(), expected);
    fs::write(&path, b"abd").unwrap();
    assert_ne!(sha256_file(&path).unwrap(), expected);
}
#[test]
fn actual_release_package_when_requested() {
    let Some(path) = std::env::var_os("KSTART_PACKAGE_FIXTURE") else {
        return;
    };
    let archive = PathBuf::from(path);
    let release = parse_metadata(
        &fs::read_to_string(archive.parent().unwrap().join("version.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(sha256_file(&archive).unwrap(), release.sha256);
    let fixture = Fixture::new();
    let package =
        extract_package(&archive, &fixture.0.join("actual-unpack"), &release.version).unwrap();
    assert!(package.root.join("kstart.exe").is_file());
    assert!(!package.root.join(UPDATER_NAME).exists());
    assert!(package.files.len() > 2);
    assert!(!package.root.join("user").exists());
}
#[test]
fn concurrent_update_lock_releases_automatically() {
    let fixture = Fixture::new();
    let target = fixture.target();
    let lock = install::acquire_lock(&target).unwrap();
    assert!(install::acquire_lock(&target).is_err());
    drop(lock);
    assert!(install::acquire_lock(&target).is_ok());
}
#[test]
fn short_path_source_and_target_use_path_components() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetShortPathNameW(path: *const u16, output: *mut u16, size: u32) -> u32;
    }
    let fixture = Fixture::new();
    let mut package = fixture.package();
    let target = fixture.target();
    let short = |path: &std::path::Path| {
        let mut result = vec![0u16; 32768];
        let size = unsafe {
            GetShortPathNameW(
                wide(&path.to_string_lossy()).as_ptr(),
                result.as_mut_ptr(),
                result.len() as u32,
            )
        };
        assert!(size > 0 && size < result.len() as u32);
        PathBuf::from(String::from_utf16_lossy(&result[..size as usize]))
    };
    // 统一源目录后只用 Path::join/strip_prefix，不依赖字符串长度。
    package.root = fs::canonicalize(short(&package.root)).unwrap();
    install_files(&package, &short(&target), "kstart.exe", || Ok(())).unwrap();
    assert_eq!(fs::read(target.join("kstart.exe")).unwrap(), b"new-program");
    assert!(!target.join("windows-x64").exists());
}
#[test]
fn metadata_utf8_and_version_comparison() {
    assert!(version("0.3.10") > version("v0.3.9"));
    assert_eq!(version("v0.3.5"), version("0.3.5"));
    assert!(parse_metadata("{}").is_err());
    let json = serde_json::json!({"version":"9.0.0","notes":"中文升级说明\n修复 \"引号\" 与 C:\\工具",
        "sha256":"a".repeat(64),"download_url":"https://github.com/makaixcom/KStart/releases/download/9.0.0/KStart-9.0.0-windows-x64.zip",
        "release_url":"https://github.com/makaixcom/KStart/releases/tag/9.0.0"});
    let release = parse_metadata(&json.to_string()).unwrap();
    assert!(release.notes.contains("\n修复 \"引号\""));
}
