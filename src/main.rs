// 发布版不弹控制台窗口 (仅 Windows)
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod builder;
mod config;
mod deps;
mod diagnose;
mod theme;

use eframe::egui;

/// 读取系统中文字体, 命中第一个可用的即返回
fn load_cjk_font() -> Vec<u8> {
    #[cfg(windows)]
    const CANDIDATES: &[&str] = &[
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyh.ttf",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
    ];
    #[cfg(not(windows))]
    const CANDIDATES: &[&str] = &[
        "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/opentype/noto/NotoSansCJKsc-Regular.otf",
        "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        "/usr/share/fonts/truetype/arphic/uming.ttc",
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ];
    if let Some(bytes) = CANDIDATES.iter().find_map(|p| std::fs::read(p).ok()) {
        return bytes;
    }
    #[cfg(not(windows))]
    {
        if let Some(bytes) = fontconfig_cjk() {
            return bytes;
        }
    }
    Vec::new()
}

/// Linux 兜底: 让 fontconfig 按「简体中文无衬线」挑一个已安装字体
#[cfg(not(windows))]
fn fontconfig_cjk() -> Option<Vec<u8>> {
    let out = std::process::Command::new("fc-match")
        .args(["-f", "%{file}", "sans-serif:lang=zh-cn"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path.is_empty() {
        return None;
    }
    std::fs::read(path).ok()
}

/// 窗口图标: 编译期嵌入 a.ico, 解码为 egui 需要的 RGBA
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
    // 字体加载长，撇到后台去, 与窗口初始化并行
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
