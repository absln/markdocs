//! Windows 资源嵌入：exe 图标 + `VERSIONINFO`，让资源管理器里的 `MarkDocs.exe`
//! 显示图标、产品名与版本号，而不是空白的默认可执行文件。
//!
//! GPUI 0.3.0 在 Windows 上通过 `LoadImageW(module, 1, ...)` 取 exe 的图标资源
//! （`gpui_platform_windows` 的 `load_icon`），所以资源编号必须是 1。

fn main() {
    #[cfg(target_os = "windows")]
    {
        use std::path::PathBuf;

        println!("cargo:rerun-if-changed=assets/logo.ico");
        println!("cargo:rerun-if-changed=build.rs");

        let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
        let icon = manifest
            .join("assets/logo.ico")
            .to_string_lossy()
            .replace('\\', "/");

        // 进程清单由 GPUI 0.3.0 自己嵌入（`gpui.manifest.xml`：Common-Controls v6、
        // PerMonitorV2 DPI、SegmentHeap 等）；这里再嵌一份会以 CVT1100 链接失败，
        // 所以本脚本只放图标与 VERSIONINFO。
        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
        let mut parts: Vec<u32> = version
            .split('.')
            .map(|part| part.parse().unwrap_or(0))
            .collect();
        parts.resize(4, 0);
        let (major, minor, patch, build) = (parts[0], parts[1], parts[2], parts[3]);

        let script = format!(
            r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},{build}
PRODUCTVERSION {major},{minor},{patch},{build}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "MarkDocs"
      VALUE "FileDescription", "MarkDocs - lightweight Markdown document editor"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "MarkDocs"
      VALUE "OriginalFilename", "MarkDocs.exe"
      VALUE "ProductName", "MarkDocs"
      VALUE "ProductVersion", "{version}"
      VALUE "LegalCopyright", "Copyright (C) 2026 zhumingwu. MIT."
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
        );

        let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("MarkDocs.rc");
        std::fs::write(&out, script).expect("failed to write the generated resource script");
        embed_resource::compile(&out, embed_resource::NONE)
            .manifest_optional()
            .expect("embed the Windows icon and version resources");
    }
}
