//! 运行主程序的升级模式，验证握手失败时退出并保留安装目录。
#![cfg(windows)]
use kstart::updater::{read_json, write_json, Job, Phase, Release, Status};
#[test]
fn main_executable_update_mode_reports_failure_without_initializing_application() {
    let fixture = std::env::temp_dir().join(format!(
        "kstart-updater-process-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&fixture).unwrap();
    let fixture = std::fs::canonicalize(fixture).unwrap();
    let worker = fixture.join("kstart.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_kstart"), &worker).unwrap();
    let target = fixture.join("installed");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("kstart.exe"), b"old-program").unwrap();
    let mut job = Job {
        protocol_version: kstart::updater::PROTOCOL_VERSION,
        release: Release {
            version: "9.0.0".into(),
            notes: "测试握手".into(),
            sha256: "a".repeat(64),
            download_url: "https://github.com/makaixcom/KStart/releases/download/9.0.0/KStart-9.0.0-windows-x64.zip".into(),
            release_url: "https://github.com/makaixcom/KStart/releases/tag/9.0.0".into(),
        },
        target: target.clone(),
        executable: "kstart.exe".into(),
        working_directory: target.clone(),
        parent_pid: 0,
        quiet: true,
    };
    write_json(&fixture.join("job.json"), &job).unwrap();
    let outcome = std::process::Command::new(&worker)
        .current_dir(&target)
        .arg("--update-job")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(!outcome.status.success());
    let status: Status = read_json(&fixture.join("status.json")).unwrap();
    assert!(matches!(status.phase, Phase::Failed));
    assert!(status.message.contains("主程序"));
    assert!(fixture.join("error.log").is_file());
    assert!(!fixture.join("update.zip").exists());
    assert_eq!(
        std::fs::read(target.join("kstart.exe")).unwrap(),
        b"old-program"
    );
    job.protocol_version += 1;
    write_json(&fixture.join("job.json"), &job).unwrap();
    let result = std::process::Command::new(&worker)
        .current_dir(&target)
        .arg("--update-job")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(!result.status.success());
    let status: Status = read_json(&fixture.join("status.json")).unwrap();
    assert!(status.message.contains("协议版本不一致"));
    std::fs::write(fixture.join("job.json"), b"{invalid").unwrap();
    let result = std::process::Command::new(&worker)
        .current_dir(&target)
        .arg("--update-job")
        .arg(&fixture)
        .output()
        .unwrap();
    assert!(!result.status.success());
    let status: Status = read_json(&fixture.join("status.json")).unwrap();
    assert!(status.message.contains("任务格式错误"));
    assert!(!fixture.join("update.zip").exists());
    assert!(!target.join("user").exists());
    assert!(!fixture.join("backup").exists());
    let root = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    assert!(fixture.starts_with(&root) && fixture != root);
    std::fs::remove_dir_all(&fixture).unwrap();
}
