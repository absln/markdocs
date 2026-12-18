//! 发布版在 Windows 上是 GUI 子系统（双击不再弹控制台黑框）。
//!
//! 但 `--register` / `--unregister` / `--take-over` 这些开关会在终端里打印结果；
//! 从 cmd / PowerShell 启动时把进程挂回父控制台，这些输出才看得见。
//! 双击启动（没有父控制台）时挂接失败，直接忽略即可。

/// 发布版带命令行开关启动时，挂到父进程的控制台上。
pub fn attach_parent_for_cli(argv: &[String]) {
    let wants_console = argv
        .iter()
        .any(|a| matches!(a.as_str(), "--register" | "--unregister" | "--take-over"));

    #[cfg(not(all(windows, not(debug_assertions))))]
    let _ = wants_console;

    #[cfg(all(windows, not(debug_assertions)))]
    if wants_console {
        // ATTACH_PARENT_PROCESS = -1；失败只说明没有父控制台（例如双击启动），忽略。
        unsafe {
            let _ = AttachConsole(u32::MAX);
        }
    }
}

#[cfg(all(windows, not(debug_assertions)))]
#[link(name = "kernel32")]
unsafe extern "system" {
    // windows-sys 的 `ATTACH_PARENT_PROCESS` 常量值就是 -1，按 DWORD 传 u32::MAX。
    fn AttachConsole(process_id: u32) -> i32;
}
