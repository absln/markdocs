//! `.md` 文件关联：读写 HKCU\Software\Classes，当前用户级、不需要管理员。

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
        .and_then(|l| {
            l.split("REG_SZ")
                .nth(1)
                .or_else(|| l.split("REG_EXPAND_SZ").nth(1))
        })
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

/// 读某个键下**指定名字**的值（`reg query` 的具名值，不是默认值）。
pub(crate) fn reg_query_value(key: &str, name: &str) -> Option<String> {
    let out = std::process::Command::new("reg")
        .args(["query", key, "/v", name])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .find(|l| l.contains(name))
        .and_then(|l| {
            l.split("REG_SZ")
                .nth(1)
                .or_else(|| l.split("REG_EXPAND_SZ").nth(1))
        })
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

/// `.md` 当前到底由谁打开：`UserChoice` 存在时会盖掉我们写的 `HKCU\Software\Classes\.md`。
///
/// 这个键带一个系统算出来的哈希，**只有系统自己能改**（设置里的「默认应用」或右键
/// 「打开方式」），第三方进程写它会被 Windows 判为篡改并弹回。所以这里只负责看清楚
/// 现状，把该走的手动路径写进返回值，不去硬碰。
fn user_choice_progid() -> Option<String> {
    reg_query_value(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.md\UserChoice",
        "ProgId",
    )
}

/// 系统的 `.md` 默认程序（设置页「集成到操作系统」那一行要显示它）
pub(crate) fn system_md_progid() -> Option<String> {
    user_choice_progid()
}

/// `.md` 是不是已经指向本程序：UserChoice 优先，其次看 `HKCU\Software\Classes\.md`
pub(crate) fn is_registered() -> bool {
    let current = user_choice_progid()
        .or_else(|| reg_query_default(r"HKCU\Software\Classes\.md"));
    current.as_deref() == Some(PROG_ID)
}

/// 根据 UserChoice 的现状给一句人话提示（`None` 表示不用提示）。
pub(crate) fn userchoice_hint(current: Option<&str>) -> Option<String> {
    match current {
        None | Some(PROG_ID) => None,
        Some(other) => Some(format!(
            "注意：系统里 .md 现在固定由 {other} 打开（UserChoice 受系统保护，程序改不了）。\
             要真正双击打开本程序，请右键任一 .md → 打开方式 → 选择其他应用 → MarkDocs，\
             或在 设置 → 应用 → 默认应用 里把 .md 改掉。"
        )),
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

    reg_add(
        &format!(r"HKCU\Software\Classes\{PROG_ID}"),
        "Markdown 文档",
    )?;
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
    // 「打开方式 → 选择其他应用」列表里要能看见本程序，靠的是 Applications 这一支；
    // 它不是默认程序，只是让用户有地方点。
    let app_key = r"HKCU\Software\Classes\Applications\MarkDocs.exe";
    reg_add(
        &format!("{app_key}\\shell\\open\\command"),
        &format!("\"{exe_s}\" \"%1\""),
    )?;
    reg_add(
        &format!("{app_key}\\DefaultIcon"),
        &format!("\"{exe_s}\",0"),
    )?;
    reg_add(app_key, "MarkDocs")?;
    reg_add(&format!("{app_key}\\FriendlyAppName"), "MarkDocs")?;

    let mut msg = format!("已把 .md 关联到 {exe_s}（当前用户级，卸载找 --unregister）");
    if let Some(hint) = userchoice_hint(user_choice_progid().as_deref()) {
        msg.push_str(&format!("\n{hint}"));
    }
    Ok(msg)
}

/// 让 `.md` 真正认我们：删掉系统的 `UserChoice`。
///
/// 这个键存着「扩展名 → 默认程序」并带一枚系统算出来的哈希，第三方进程**写**它会被
/// Windows 判成篡改（还会把用户弹回「选择应用」），但**删**它是允许的：删掉之后系统
/// 退回按 `HKCU\Software\Classes\.md` 找，也就是我们 `--register` 写的那个 ProgID。
/// 代价是顶掉原来的默认程序（本机是 Typora），所以只在用户显式加 `--take-over` 时才做。
pub(crate) fn take_over_extension() -> String {
    reg_delete_tree(
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\.md\UserChoice",
    );
    match user_choice_progid() {
        // 删完还有：系统在别处（组策略/漫游配置）又填回来了，只能请人手动改
        Some(other) => format!(
            "没能顶掉原来的默认程序（现在仍是 {other}），请到 设置 → 默认应用 里手动选 MarkDocs"
        ),
        None => "已清掉 .md 的默认程序记录，现在双击 .md 会走本程序".to_string(),
    }
}

pub(crate) fn unregister_extension() -> Result<String, String> {
    // 还原 .md 原来的指向；原来没有就删掉这个键，让系统回到「未关联」
    match assoc_backup_file().and_then(|f| std::fs::read_to_string(f).ok()) {
        Some(prev) if !prev.trim().is_empty() && prev.trim() != PROG_ID => {
            reg_add(r"HKCU\Software\Classes\.md", prev.trim())?;
        }
        _ => reg_delete_tree(r"HKCU\Software\Classes\.md"),
    }
    reg_delete_tree(&format!(r"HKCU\Software\Classes\{PROG_ID}"));
    // 「打开方式」列表里那一项也跟着撤掉，否则会留一个点了报错的条目
    reg_delete_tree(r"HKCU\Software\Classes\Applications\MarkDocs.exe");
    if let Some(f) = assoc_backup_file() {
        let _ = std::fs::remove_file(f);
    }
    Ok("已取消 .md 关联".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hint_silent_when_free_or_already_ours() {
        // 没有 UserChoice：我们写的 HKCU\Software\Classes\.md 就是生效的，不用提示
        assert!(userchoice_hint(None).is_none());
        // UserChoice 已经指向我们：也不必提示
        assert!(userchoice_hint(Some(PROG_ID)).is_none());
    }

    #[test]
    fn hint_points_at_manual_switch_when_someone_else_owns_it() {
        // 真机上 .md 被 Typora 的 UserChoice 占着，这是最常见的落地场景
        let h = userchoice_hint(Some("Applications\\Typora.exe")).unwrap();
        assert!(h.contains("Typora"), "{h}");
        // 必须给出用户能自己走的路径，而不是让我们去硬改哈希
        assert!(h.contains("打开方式") && h.contains("默认应用"), "{h}");
    }
}
