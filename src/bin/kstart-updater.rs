//! 独立的原生升级程序，由 KStart 创建任务并启动。
#![cfg_attr(not(test), windows_subsystem = "windows")]
fn main() {
    let args: Vec<_> = std::env::args_os().collect();
    if args.len() == 3 && args[1] == "--job" {
        if let Err(error) = kstart::updater::execute_job(std::path::Path::new(&args[2])) {
            eprintln!("{error}");
            std::process::exit(1);
        }
    } else {
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                0,
                kstart::updater::wide("请在 KStart 中选择“检查升级”来启动升级程序。").as_ptr(),
                kstart::updater::wide("KStart 升级程序").as_ptr(),
                0x40,
            );
        }
    }
}
