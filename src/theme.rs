#![allow(dead_code)]
//! 主题配色 —— 逐项复制自 NuitkaGUI/styles/light.qss 与 dark.qss。
//!
//! 日志区配色来自 modules/app.py 的 LOG_STYLES / LOG_COLOR_SETS；
//! 状态色来自 _on_build_done（成功 #56d075ff / 失败 #FF3B30）。

use eframe::egui;
use egui::{Color32, FontFamily, FontId, Stroke, TextStyle};

/// 一套完整配色
#[derive(Clone, Copy)]
pub struct Palette {
    pub name: &'static str,

    // ---- QMainWindow / QGroupBox ----
    pub win_bg: Color32,       // QMainWindow background
    pub group_bg: Color32,     // QGroupBox background
    pub group_border: Color32, // QGroupBox border
    pub group_title: Color32,  // QGroupBox::title color

    // ---- 文字 ----
    pub text: Color32,  // QWidget color
    pub label: Color32, // QLabel color
    pub hint: Color32,  // QLabel[hint="true"]

    // ---- 输入框 QLineEdit / QComboBox / QSpinBox ----
    pub input_bg: Color32,
    pub input_border: Color32,
    pub focus_border: Color32,

    // ---- 主按钮 QPushButton#primaryBtn ----
    pub primary: Color32,
    pub primary_hover: Color32,
    pub primary_pressed: Color32,
    pub primary_disabled_bg: Color32,
    pub primary_disabled_fg: Color32,

    // ---- 普通按钮 QPushButton ----
    pub btn_bg: Color32,
    pub btn_hover_bg: Color32,
    pub btn_hover_border: Color32,
    pub btn_pressed_bg: Color32,
    pub btn_disabled_fg: Color32,
    pub btn_disabled_bg: Color32,
    pub btn_disabled_border: Color32,

    // ---- QTabWidget / QTabBar ----
    pub pane_bg: Color32,
    pub pane_border: Color32,
    pub tab_bg: Color32,
    pub tab_border: Color32,
    pub tab_text: Color32,
    pub tab_sel_bg: Color32,
    pub tab_sel_text: Color32,
    pub tab_hover_bg: Color32,

    // ---- 选中 / 菜单 ----
    pub selection_bg: Color32,
    pub selection_text: Color32,
    pub menu_bg: Color32,
    pub menu_text: Color32,
    pub menu_sel_bg: Color32,

    // ---- 滚动条 ----
    pub scroll_handle: Color32,
    pub scroll_handle_hover: Color32,

    // ---- 状态栏 ----
    pub status_text: Color32,
    pub status_success: Color32,
    pub status_fail: Color32,

    // ---- 日志区 (QPlainTextEdit + LOG_COLOR_SETS) ----
    pub log_bg: Color32,
    pub log_border: Color32,
    pub log_text: Color32,
    pub log_cmd: Color32,
    pub log_ok: Color32,
    pub log_warn: Color32,
    pub log_error: Color32,
}

/// 浅色主题
pub static LIGHT: Palette = Palette {
    name: "light",

    win_bg: Color32::from_rgb(0xF4, 0xF6, 0xF9),
    group_bg: Color32::from_rgb(0xFA, 0xF7, 0xF7),
    group_border: Color32::from_rgb(0xE1, 0xE6, 0xED),
    group_title: Color32::from_rgb(0x2F, 0x3B, 0x4D),

    text: Color32::from_rgb(0x1F, 0x23, 0x28),
    label: Color32::from_rgb(0x2F, 0x3B, 0x4D),
    hint: Color32::from_rgb(0x5F, 0x6B, 0x7D),

    input_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    input_border: Color32::from_rgb(0xD5, 0xDC, 0xE5),
    focus_border: Color32::from_rgb(0x2D, 0x8C, 0xF0),

    primary: Color32::from_rgb(0x2D, 0x8C, 0xF0),
    primary_hover: Color32::from_rgb(0x23, 0x7F, 0xE0),
    primary_pressed: Color32::from_rgb(0x1B, 0x6F, 0xC9),
    primary_disabled_bg: Color32::from_rgb(0xA8, 0xC8, 0xEE),
    primary_disabled_fg: Color32::from_rgb(0xEA, 0xF2, 0xFC),

    btn_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    btn_hover_bg: Color32::from_rgb(0xF0, 0xF4, 0xFA),
    btn_hover_border: Color32::from_rgb(0xB8, 0xC6, 0xD9),
    btn_pressed_bg: Color32::from_rgb(0xE3, 0xEC, 0xF7),
    btn_disabled_fg: Color32::from_rgb(0x87, 0x94, 0xA6),
    btn_disabled_bg: Color32::from_rgb(0xF2, 0xF4, 0xF7),
    btn_disabled_border: Color32::from_rgb(0xE8, 0xEC, 0xF2),

    pane_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    pane_border: Color32::from_rgb(0xE3, 0xE8, 0xEF),
    tab_bg: Color32::from_rgb(0xEE, 0xF1, 0xF5),
    tab_border: Color32::from_rgb(0xE3, 0xE8, 0xEF),
    tab_text: Color32::from_rgb(0x3F, 0x4F, 0x63),
    tab_sel_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    tab_sel_text: Color32::from_rgb(0x2D, 0x8C, 0xF0),
    tab_hover_bg: Color32::from_rgb(0xF5, 0xF8, 0xFC),

    selection_bg: Color32::from_rgb(0xE8, 0xF1, 0xFD),
    selection_text: Color32::from_rgb(0x2D, 0x8C, 0xF0),
    menu_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    menu_text: Color32::from_rgb(0x00, 0x00, 0x00),
    menu_sel_bg: Color32::from_rgb(0xE8, 0xF1, 0xFD),

    scroll_handle: Color32::from_rgb(0xC3, 0xCC, 0xD8),
    scroll_handle_hover: Color32::from_rgb(0xA8, 0xB4, 0xC4),

    status_text: Color32::from_rgb(0x3F, 0x4F, 0x63),
    status_success: Color32::from_rgb(0x34, 0xC7, 0x59),
    status_fail: Color32::from_rgb(0xFF, 0x3B, 0x30),

    log_bg: Color32::from_rgb(0xF7, 0xF9, 0xFC),
    log_border: Color32::from_rgb(0xB8, 0xC6, 0xD9),
    log_text: Color32::from_rgb(0x1F, 0x23, 0x28),
    log_cmd: Color32::from_rgb(0x0F, 0x5C, 0xAD),
    log_ok: Color32::from_rgb(0x1E, 0x7D, 0x33),
    log_warn: Color32::from_rgb(0xA0, 0x6A, 0x00),
    log_error: Color32::from_rgb(0xD1, 0x1F, 0x1F),
};

/// 暗色主题 —— 完全对应 dark.qss
pub static DARK: Palette = Palette {
    name: "dark",

    win_bg: Color32::from_rgb(0x1E, 0x1F, 0x22),
    group_bg: Color32::from_rgb(0x2B, 0x2D, 0x31),
    group_border: Color32::from_rgb(0x3F, 0x42, 0x48),
    group_title: Color32::from_rgb(0xF2, 0xF3, 0xF5),

    text: Color32::from_rgb(0xE6, 0xE6, 0xE6),
    label: Color32::from_rgb(0xD0, 0xD4, 0xDA),
    hint: Color32::from_rgb(0xA8, 0xAD, 0xB5),

    input_bg: Color32::from_rgb(0x2F, 0x31, 0x36),
    input_border: Color32::from_rgb(0x4A, 0x4D, 0x55),
    focus_border: Color32::from_rgb(0x4D, 0x9F, 0xFF),

    primary: Color32::from_rgb(0x2D, 0x8C, 0xF0),
    primary_hover: Color32::from_rgb(0x4D, 0x9F, 0xFF),
    primary_pressed: Color32::from_rgb(0x1B, 0x6F, 0xC9),
    primary_disabled_bg: Color32::from_rgb(0x2B, 0x4A, 0x6E),
    primary_disabled_fg: Color32::from_rgb(0x9D, 0xB4, 0xCC),

    btn_bg: Color32::from_rgb(0x3A, 0x3D, 0x43),
    btn_hover_bg: Color32::from_rgb(0x44, 0x47, 0x4E),
    btn_hover_border: Color32::from_rgb(0x5A, 0x5E, 0x66),
    btn_pressed_bg: Color32::from_rgb(0x50, 0x54, 0x5C),
    btn_disabled_fg: Color32::from_rgb(0x6F, 0x73, 0x7B),
    btn_disabled_bg: Color32::from_rgb(0x31, 0x33, 0x38),
    btn_disabled_border: Color32::from_rgb(0x3A, 0x3D, 0x43),

    pane_bg: Color32::from_rgb(0x2B, 0x2D, 0x31),
    pane_border: Color32::from_rgb(0x3F, 0x42, 0x48),
    tab_bg: Color32::from_rgb(0x26, 0x27, 0x2B),
    tab_border: Color32::from_rgb(0x3F, 0x42, 0x48),
    tab_text: Color32::from_rgb(0xA8, 0xAD, 0xB5),
    tab_sel_bg: Color32::from_rgb(0x2B, 0x2D, 0x31),
    tab_sel_text: Color32::from_rgb(0x4D, 0x9F, 0xFF),
    tab_hover_bg: Color32::from_rgb(0x30, 0x32, 0x38),

    selection_bg: Color32::from_rgb(0x2D, 0x4D, 0x78),
    selection_text: Color32::from_rgb(0xFF, 0xFF, 0xFF),
    menu_bg: Color32::from_rgb(0x2B, 0x2D, 0x31),
    menu_text: Color32::from_rgb(0xD0, 0xD4, 0xDA),
    menu_sel_bg: Color32::from_rgb(0x2D, 0x4D, 0x78),

    scroll_handle: Color32::from_rgb(0x4A, 0x4D, 0x55),
    scroll_handle_hover: Color32::from_rgb(0x5A, 0x5E, 0x66),

    status_text: Color32::from_rgb(0xA8, 0xAD, 0xB5),
    status_success: Color32::from_rgb(0x34, 0xC7, 0x59),
    status_fail: Color32::from_rgb(0xFF, 0x3B, 0x30),

    log_bg: Color32::from_rgb(0x11, 0x12, 0x14),
    log_border: Color32::from_rgb(0x3F, 0x42, 0x48),
    log_text: Color32::from_rgb(0xD4, 0xD4, 0xD4),
    log_cmd: Color32::from_rgb(0x5A, 0xA7, 0xE0),
    log_ok: Color32::from_rgb(0x6F, 0xD1, 0x8A),
    log_warn: Color32::from_rgb(0xE5, 0xC0, 0x7B),
    log_error: Color32::from_rgb(0xF2, 0x6D, 0x6D),
};

pub fn palette(name: &str) -> &'static Palette {
    if name == "dark" {
        &DARK
    } else {
        &LIGHT
    }
}

/// 应用调色板到 egui 全局样式 (Visuals + 字号)
pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.name == "dark" {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };

    v.override_text_color = Some(p.text);
    v.panel_fill = p.win_bg;
    v.window_fill = p.pane_bg; // QMenu / QMessageBox 背景
    v.extreme_bg_color = p.input_bg;
    v.faint_bg_color = p.group_bg;
    v.window_stroke = Stroke::new(1.0_f32, p.pane_border);
    v.hyperlink_color = p.primary;

    v.selection.bg_fill = p.selection_bg;
    v.selection.stroke = Stroke::new(1.0_f32, p.primary);

    // QLineEdit / QComboBox / QSpinBox
    v.widgets.noninteractive.bg_fill = p.input_bg;
    v.widgets.noninteractive.weak_bg_fill = p.input_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.input_border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);

    // QPushButton
    v.widgets.inactive.bg_fill = p.btn_bg;
    v.widgets.inactive.weak_bg_fill = p.btn_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, p.input_border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.label);

    v.widgets.hovered.bg_fill = p.btn_hover_bg;
    v.widgets.hovered.weak_bg_fill = p.btn_hover_bg;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.btn_hover_border);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.label);

    v.widgets.active.bg_fill = p.btn_pressed_bg;
    v.widgets.active.weak_bg_fill = p.btn_pressed_bg;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.input_border);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.label);

    v.widgets.open.bg_fill = p.btn_hover_bg;
    v.widgets.open.weak_bg_fill = p.btn_hover_bg;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.input_border);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.label);

    // 字号: QSS 9.5pt ≈ 12.7px
    let mut text_styles = std::collections::BTreeMap::new();
    text_styles.insert(
        TextStyle::Heading,
        FontId::new(15.0, FontFamily::Proportional),
    );
    text_styles.insert(TextStyle::Body, FontId::new(13.0, FontFamily::Proportional));
    text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    text_styles.insert(
        TextStyle::Small,
        FontId::new(11.0, FontFamily::Proportional),
    );
    text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );

    ctx.style_mut(|style| {
        style.visuals = v;
        style.text_styles = text_styles;
        style.spacing.item_spacing = egui::vec2(8.0, 6.0);
        style.spacing.button_padding = egui::vec2(10.0, 4.0);
        style.spacing.interact_size.y = 24.0;
    });
}
