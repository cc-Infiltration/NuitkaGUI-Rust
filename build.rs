fn main() {
    // 非 Windows 目标不生成 PE 资源 (winres 在 Unix 上也能编译, 只是用不到)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    #[cfg(windows)]
    embed_windows_resources();
}

/// 把 a.ico 与版本信息嵌入 PE 资源
#[cfg(windows)]
fn embed_windows_resources() {
    winres::WindowsResource::new()
        .set_icon("a.ico")
        .set("ProductName", "Nuitka 打包工具")
        .set("FileDescription", "Nuitka 打包工具 (Rust 版)")
        .compile()
        .expect("嵌入 a.ico 到 PE 资源失败");
}
