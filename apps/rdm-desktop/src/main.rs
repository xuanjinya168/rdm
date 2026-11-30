#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if let Err(error) = rdm_desktop::run() {
        eprintln!("RDM 启动失败: {error:#}");
        std::process::exit(1);
    }
}
