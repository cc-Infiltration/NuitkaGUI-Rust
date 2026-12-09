fn main() {
    // 仅 Windows 目标: 把 a.ico 编进 PE 资源, 让 exe 在资源管理器里也显示图标
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    winres::WindowsResource::new()
        .set_icon("a.ico")
        .set("ProductName", "Nuitka 打包工具")
        .set("FileDescription", "Nuitka 打包工具 (Rust 版)")
        .compile()
        .expect("嵌入 a.ico 到 PE 资源失败");
}
