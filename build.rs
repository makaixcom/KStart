use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    // 装饰图标是可选资源：缺失或不可读时嵌入空数据，由绘制端跳过。
    // 生成到 OUT_DIR，避免 include_bytes! 对源资源文件形成强制依赖。
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut optional_icons = String::new();
    // 监听父目录也能发现图标目录被删除或重新创建，避免监听缺失文件导致每次重编译。
    println!("cargo:rerun-if-changed=assets");
    for name in ["ctx_add_file", "ctx_add_dir", "ctx_add_sys", "ctx_search",
        "im_props", "im_edit", "im_delete", "im_schedule", "menu_options",
        "menu_skin", "menu_schedule", "menu_exit", "cat_laptop"] {
        let path = format!("assets/icons/{name}.png");
        let bytes = fs::read(path).unwrap_or_default();
        optional_icons.push_str(&format!("pub const {}: &[u8] = &{:?};\n",
            name.to_ascii_uppercase(), bytes));
    }
    fs::write(out_dir.join("optional_icons.rs"), optional_icons)
        .expect("无法写入可选图标生成文件");
    println!("cargo:rerun-if-changed=icons/app.ico");
    println!("cargo:rerun-if-changed=icons/app.rc");
    println!("cargo:rerun-if-changed=icons/app.manifest");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    let mut candidates = Vec::new();
    if let Some(path) = env::var_os("RC") { candidates.push(PathBuf::from(path)); }
    if let Some(path) = env::var_os("WindowsSdkDir") { candidates.push(PathBuf::from(path).join("bin")); }
    candidates.extend([PathBuf::from("C:/Program Files (x86)/Windows Kits/10/bin"),
        PathBuf::from("E:/Windows Kits/10/bin")]);
    let compiler = candidates.iter().find_map(|path| {
        if path.is_file() { return Some(path.clone()); }
        let mut versions = fs::read_dir(path).ok()?.flatten().map(|entry| entry.path()).collect::<Vec<_>>();
        versions.sort();
        versions.into_iter().rev().map(|version| version.join("x64/rc.exe")).find(|path| path.is_file())
    }).unwrap_or_else(|| PathBuf::from("rc.exe"));
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.res");
    let status = Command::new(compiler).arg("/nologo").arg("/fo").arg(&output)
        .arg("icons/app.rc").status().expect("无法运行 Windows 资源编译器");
    assert!(status.success(), "应用图标资源编译失败");
    println!("cargo:rustc-link-arg={}", output.display());
}
