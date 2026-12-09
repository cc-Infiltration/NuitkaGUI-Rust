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

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([900.0, 640.0])
            .with_title("Nuitka 打包工具"),
        ..Default::default()
    };

    eframe::run_native(
        "Nuitka 打包工具",
        options,
        Box::new(|cc| {
            // 首帧前的占位主题, 真实主题在 app.update 里按配置应用
            theme::apply(&cc.egui_ctx, &theme::LIGHT);

            // 中文字体: 只读一个文件, 避免启动时多次 IO
            let cjk = load_cjk_font();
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

            Ok(Box::new(app::NuitkaApp::new(cc)) as Box<dyn eframe::App>)
        }),
    )
}
