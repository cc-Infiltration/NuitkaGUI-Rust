// 发布版不弹控制台窗口
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! Nuitka 打包工具 (Rust 版)。
//!
//! 模块划分:
//! - `app`      界面与交互 (egui)
//! - `theme`    配色, 取自 Python 版 light.qss / dark.qss
//! - `builder`  Nuitka 命令构造与子进程执行
//! - `diagnose` 日志分级、失败诊断、错误片段提取
//! - `config`   配置读写 (JSON + SHA-256)
//! - `deps`     环境检查、编译器探测、插件发现

mod app;
mod builder;
mod config;
mod deps;
mod diagnose;
mod theme;

use eframe::egui;

/// 读取系统中文字体, 命中第一个可用的即返回
fn load_cjk_font() -> Vec<u8> {
    const CANDIDATES: [&str; 4] = [
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyh.ttf",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
    ];
    CANDIDATES
        .iter()
        .find_map(|p| std::fs::read(p).ok())
        .unwrap_or_default()
}

/// 窗口图标: 编译期嵌入 a.ico (含 16~256 多尺寸), 解码为 egui 需要的 RGBA
fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../a.ico"))
        .ok()?
        .into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    })
}

fn main() -> eframe::Result<()> {
    // 字体文件较大, 先把读取丢到后台, 与窗口/GL 初始化并行
    let font = std::thread::spawn(load_cjk_font);
    // 配置只读一次: 首帧前就是最终主题, 避免启动后再重建一次样式
    let loaded = config::load_config_checked();
    let palette = theme::palette(&loaded.cfg.theme);

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1100.0, 720.0])
        .with_min_inner_size([900.0, 640.0])
        .with_title("Nuitka 打包工具");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Nuitka 打包工具",
        options,
        Box::new(move |cc| {
            theme::apply(&cc.egui_ctx, palette);

            let cjk = font.join().unwrap_or_default();
            if !cjk.is_empty() {
                let mut fonts = egui::FontDefinitions::default();
                fonts
                    .font_data
                    .insert("cjk".to_owned(), egui::FontData::from_owned(cjk).into());
                fonts
                    .families
                    .entry(egui::FontFamily::Proportional)
                    .or_default()
                    .insert(0, "cjk".to_owned());
                fonts
                    .families
                    .entry(egui::FontFamily::Monospace)
                    .or_default()
                    .push("cjk".to_owned());
                cc.egui_ctx.set_fonts(fonts);
            }

            Ok(Box::new(app::NuitkaApp::new(loaded)) as Box<dyn eframe::App>)
        }),
    )
}
