//! `.md` 文件关联：读写 HKCU\Software\Classes，当前用户级、不需要管理员。

use std::process::Command;
use crate::persist::PROG_ID;

/// 读注册表里某个键的默认值（`reg query` 输出的最后一段）。
pub(crate) fn reg_query_default(key: &str) -> Option<String> {
    let out = std::process::Command::new("reg")
        .args(["query", key, "/ve"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    // 输出形如：`    (默认)    REG_SZ    C:\path\app.exe`
    text.lines()
        .find(|l| l.contains("REG_SZ") || l.contains("REG_EXPAND_SZ"))
        .and_then(|l| l.split("REG_SZ").nth(1).or_else(|| l.split("REG_EXPAND_SZ").nth(1)))
        .map(|v| v.trim().to_string())
        // 键存在但没设值，`reg query` 会吐「(value not set)」，别把它当成真的值
        .filter(|v| !v.is_empty() && !v.contains("value not set"))
}

pub(crate) fn reg_add(key: &str, value: &str) -> Result<(), String> {
    let out = std::process::Command::new("reg")
        .args(["add", key, "/ve", "/d", value, "/f"])
        .output()
        .map_err(|e| format!("调不起 reg.exe：{e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub(crate) fn reg_delete_tree(key: &str) {
    let _ = std::process::Command::new("reg")
        .args(["delete", key, "/f"])
        .output();
}

/// 关联备份文件：记下 `.md` 原来指向哪个 ProgID，卸载时还原。
pub(crate) fn assoc_backup_file() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("APPDATA").map(std::path::PathBuf::from)?;
    Some(base.join("MarkDocs").join("assoc-backup.txt"))
}

/// 注册 `.md` 关联（HKCU，不需要管理员）。
///
/// 只写 HKCU\Software\Classes：这是「当前用户」级别的关联，不污染系统级设置，
/// 也不需要提权——要求管理员权限的安装器是这类小工具最容易被劝退的第一步。
pub(crate) fn register_extension() -> Result<String, String> {
    let exe = std::env::current_exe().map_err(|e| format!("取不到自身路径：{e}"))?;
    let exe_s = exe.display().to_string();

    // 先备份原来的 .md → ProgID 指向，只备份一次（重复注册不要被自己覆盖）
    if let Some(f) = assoc_backup_file() {
        if !f.exists() {
            if let Some(dir) = f.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let prev = reg_query_default(r"HKCU\Software\Classes\.md").unwrap_or_default();
            // 上一次注册留下的值（`MarkDocs.md`）不算「原值」，否则重复注册会把自己
            // 备份成原值，卸载时又把 `.md` 指回一个已经删掉的 ProgID
            let prev = if prev == PROG_ID { String::new() } else { prev };
            let _ = std::fs::write(&f, format!("{prev}\n"));
        }
    }

    reg_add(&format!(r"HKCU\Software\Classes\{PROG_ID}"), "Markdown 文档")?;
    reg_add(
        &format!(r"HKCU\Software\Classes\{PROG_ID}\DefaultIcon"),
        &format!("\"{exe_s}\",0"),
    )?;
    reg_add(
        &format!(r"HKCU\Software\Classes\{PROG_ID}\shell\open\command"),
        &format!("\"{exe_s}\" \"%1\""),
    )?;
    // 「打开方式」列表里的名字
    reg_add(
        &format!(r"HKCU\Software\Classes\{PROG_ID}\Application"),
        "MarkDocs",
    )?;
    reg_add(r"HKCU\Software\Classes\.md", PROG_ID)?;
    Ok(format!("已把 .md 关联到 {exe_s}（双击即用，卸载找 --unregister）"))
}

pub(crate) fn unregister_extension() -> Result<String, String> {
    // 还原 .md 原来的指向；原来没有就删掉这个键，让系统回到「未关联」
    match assoc_backup_file().and_then(|f| std::fs::read_to_string(f).ok()) {
        Some(prev)
            if !prev.trim().is_empty() && prev.trim() != PROG_ID =>
        {
            reg_add(r"HKCU\Software\Classes\.md", prev.trim())?;
        }
        _ => reg_delete_tree(r"HKCU\Software\Classes\.md"),
    }
    reg_delete_tree(&format!(r"HKCU\Software\Classes\{PROG_ID}"));
    if let Some(f) = assoc_backup_file() {
        let _ = std::fs::remove_file(f);
    }
    Ok("已取消 .md 关联".to_string())
}

