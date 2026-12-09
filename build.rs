fn main() {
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
