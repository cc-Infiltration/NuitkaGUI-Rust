//! egui 主界面
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use eframe::egui;
use egui::{Align, Color32, CornerRadius, Margin, RichText, ScrollArea, Stroke};

use crate::builder::{self, run_build, BuildConfig, LogMsg};
use crate::config;
use crate::deps;
use crate::diagnose::{self, LineKind};
use crate::theme::{self, Palette};

// ============= 插件列表 (对齐 app.py PLUGIN_GROUPS) =============

const PLUGIN_GROUPS: &[(&str, &[(&str, &str)])] = &[
    (
        "GUI / 图形界面",
        &[
            ("pyside6", "PySide6 (Qt for Python) 应用"),
            ("pyside2", "PySide2 (Qt for Python) 应用"),
            ("pyqt6", "PyQt6 应用"),
            ("pyqt5", "PyQt5 应用"),
            ("tk-inter", "Tkinter 界面 (自动包含 TCL 运行库)"),
            ("kivy", "Kivy 多媒体应用"),
            ("glfw", "GLFW OpenGL 窗口程序"),
            ("pywebview", "pywebview 轻量级网页界面"),
            ("gi", "GTK / PyGObject (gi) 应用"),
            ("pmw-freezer", "Pmw (Tkinter 组件库) 应用"),
            ("no-qt", "目标程序完全不依赖 Qt 时使用, 排除 Qt 相关处理"),
        ],
    ),
    (
        "压缩 / 兼容",
        &[
            ("upx", "UPX 压缩可执行文件 (需先安装 UPX, 未安装时选项标红)"),
            ("anti-bloat", "剔除冗余依赖与警告噪音, 减小体积、加快编译"),
            (
                "dll-files",
                "按第三方包配置自动打入相关 dll; 可能增大产物体积, 谨慎使用",
            ),
            ("delvewheel", "修复 delvewheel 打包的 wheel (含外部 dll)"),
            ("enum-compat", "enum34 兼容补丁 (仅旧依赖需要)"),
            ("dill-compat", "dill 序列化兼容支持"),
            ("pbr-compat", "pbr 打包兼容支持"),
        ],
    ),
    (
        "数据科学 / 机器学习",
        &[
            ("numpy", "NumPy 数值计算库"),
            ("matplotlib", "Matplotlib 绘图库"),
            ("tensorflow", "TensorFlow 深度学习框架"),
            ("torch", "PyTorch 深度学习框架"),
            ("torch-hub", "PyTorch Hub 预训练模型下载"),
            ("torch-jit", "PyTorch JIT (TorchScript) 模型"),
            ("transformers", "Hugging Face Transformers 模型"),
            ("spacy", "spaCy 自然语言处理库"),
        ],
    ),
    (
        "并发 / 网络",
        &[
            ("trio", "Trio 异步框架"),
            ("gevent", "gevent 协程库"),
            ("eventlet", "eventlet 协程库"),
            (
                "multiprocessing",
                "multiprocessing 多进程 (用到多进程时勾选)",
            ),
            ("playwright", "Playwright 浏览器自动化"),
        ],
    ),
    (
        "内部 / 高级",
        &[
            ("pylint-warnings", "遵循 pylint 注释控制隐式导入"),
            ("pkg-resources", "pkg_resources 入口点 (entry points) 支持"),
            ("options-nanny", "检查 Nuitka 选项组合是否合理"),
            ("implicit-imports", "允许插件声明隐式导入 (调试缺失模块用)"),
            ("source-inclusion", "将源码包含进产物, 便于回溯调试"),
            ("data-files", "自动包含已安装包内的数据文件"),
        ],
    ),
];

// ============= GroupBox =============
// QSS: margin-top:14px 留出标题空间, title 浮在边框上, 圆角 8px

fn group_box(ui: &mut egui::Ui, p: &Palette, title: &str, content: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(8.0);
    // 组框宽度铺满父容器
    let full_w = ui.available_width();

    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.label(RichText::new(title).strong().color(p.group_title));
    });

    egui::Frame::default()
        .fill(p.group_bg)
        .stroke(Stroke::new(1.0_f32, p.group_border))
        .corner_radius(CornerRadius::same(8u8))
        .inner_margin(Margin::symmetric(8i8, 8i8))
        .show(ui, |ui| {
            // 内容最小宽度 = 父宽 - 左右内边距 (8*2), 保证边框铺满
            ui.set_min_width((full_w - 16.0).max(0.0));
            content(ui);
        });
}

// ============= 三体动画指示器 =============
//
// 三点构成三角形整体自转, 各点沿径向摆动并叠加缩放/透明度变化, 表示任务进行中。

/// 指示器尺寸 36x36 / 自转速度 0.8 / 全局透明度 0.7 / 颜色 #C19A6B
const TB_SIZE: f32 = 36.0;
const TB_SPEED: f32 = 0.8;
const TB_ALPHA: f32 = 0.7;
/// 三角形三个顶点角度 (度): 顶 / 左下 / 右下
const TB_BASE_ANGLES: [f32; 3] = [90.0, 210.0, 330.0];
/// 摆动相位 (三点错开)
const TB_PHASES: [f32; 3] = [-0.3, -0.15, 0.0];

fn three_body_indicator(ui: &mut egui::Ui, t: f32, running: bool) {
    // 固定占位, 未运行时留空 (对应 setFixedSize + paintEvent 直接 return)
    let (rect, _resp) = ui.allocate_exact_size(egui::vec2(TB_SIZE, TB_SIZE), egui::Sense::hover());
    if !running {
        return;
    }

    let painter = ui.painter();
    let center = rect.center();
    let radius = TB_SIZE * 0.19; // 三角形外接圆半径(收缩防溢出)
    let dot_d = TB_SIZE * 0.28; // 圆点直径
    let spin = (t / (TB_SPEED * 2.5)) * 360.0; // 整体自转
    let two_pi = std::f32::consts::TAU;

    for idx in 0..3 {
        let mut m = (two_pi * (t / TB_SPEED) + two_pi * TB_PHASES[idx]).sin();
        if idx == 2 {
            m = -m; // 第三个圆点反向摆动
        }
        let scale = 1.0 - 0.35 * m.abs(); // 0.65 ~ 1.0
        let alpha = 1.0 - 0.20 * m.abs(); // 0.8 ~ 1.0
        let rad = radius * (1.0 + 0.66 * m); // 径向摆动 ±66%
        let a = (spin + TB_BASE_ANGLES[idx]).to_radians();
        let pos = egui::pos2(center.x + rad * a.cos(), center.y - rad * a.sin());
        let a8 = (255.0 * TB_ALPHA * alpha).clamp(0.0, 255.0) as u8;
        painter.circle_filled(
            pos,
            dot_d * scale / 2.0,
            Color32::from_rgba_unmultiplied(0xC1, 0x9A, 0x6B, a8),
        );
    }
}

// ============= 应用状态 =============

const TAB_SPECS: &[&str] = &["基本选项", "插件", "数据与模块", "元信息", "高级", "解释器"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StatusLevel {
    Normal,
    Success,
    Error,
}

pub struct NuitkaApp {
    cfg: config::Config,
    building: bool,
    stop: Arc<AtomicBool>,
    tx: Option<Sender<LogMsg>>,
    rx: Option<Receiver<LogMsg>>,
    aux_rx: Option<Receiver<LogMsg>>,
    /// 后台插件扫描结果 (Nuitka 插件名列表, 版本号); None=尚未开始扫描
    plugin_rx: Option<Receiver<(Vec<String>, String)>>,
    /// 后台智能勾选结果
    smart_rx: Option<Receiver<Vec<String>>>,
    /// 解释器页: 已发现列表 / 后台扫描通道 / 是否已扫描过
    pythons: Vec<deps::PythonInfo>,
    python_rx: Option<Receiver<Vec<deps::PythonInfo>>>,
    python_scanned: bool,
    need_scan_python: bool,
    need_pick_python: bool,

    log_lines: Vec<(String, LogLevel)>,
    log_open: bool,
    /// 日志面板固定高度, 仅由拖动条改写, 内容/滚动不影响
    log_height: f32,
    auto_scroll: bool,
    jump_to_error: Option<usize>,
    /// 本轮构建从子进程实际收到的输出行数 (用于判断是否"启动阶段就退出")
    proc_lines: usize,
    tab: usize,
    theme: String,
    applied_theme: String,
    /// 运行时自动发现的插件分组 (None=尚未扫描; 首次进入插件页签时扫描)
    plugin_groups: Option<Vec<(String, Vec<(String, String)>)>>,
    /// 是否成功自动发现 Nuitka 插件 (false=回退内置列表)
    plugin_auto: bool,
    /// Nuitka 版本 (用于插件页提示文案)
    nuitka_ver: String,
    need_plugin_refresh: bool,

    status_text: String,
    status_level: StatusLevel,
    status_timer: Option<Instant>,
    /// 三体动画起点 (setRunning(true) 时 restart)
    anim_start: Instant,

    popup: Option<(String, String)>,
    /// 弹窗「确定」代表确认退出
    popup_confirm_close: bool,
    /// 用户已确认退出, 允许关闭窗口
    allow_close: bool,
    /// 环境检查发现的 Nuitka 状态: ""=正常 / "install" / "upgrade"
    env_nuitka_fix: String,

    need_start: bool,
    need_cancel: bool,
    need_save: bool,
    need_env_check: bool,
    need_nuitka_fix: bool,
    need_smart_plugins: bool,
    need_browse_script: bool,
    need_browse_output_dir: bool,
    need_browse_icon: bool,
    /// 数据目录/文件页: 点击「添加」后需要调起系统选择器
    need_add_data_dir: bool,
    need_add_data_file: bool,
}

#[derive(Debug, Clone, Copy)]
enum LogLevel {
    Line,
    Warn,
    Error,
    Ok,
    Cmd,
}

impl NuitkaApp {
    pub fn new(loaded: config::LoadOutcome) -> Self {
        // 配置校验失败/损坏的提示直接进入日志, 避免用户无感知丢配置
        let mut log_lines = Vec::new();
        if let Some(w) = loaded.warning {
            log_lines.push((w, LogLevel::Warn));
        }
        let cfg = loaded.cfg;
        // 应用配置里手选的解释器: 所有探测与打包都用这条完整路径
        builder::set_python_override(if cfg.python.trim().is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(cfg.python.trim()))
        });
        let theme = cfg.theme.clone();
        Self {
            // 主题已在首帧前应用, 这里记录当前值避免 update 里重复重建样式
            applied_theme: theme.clone(),
            theme,
            cfg,
            building: false,
            stop: Arc::new(AtomicBool::new(false)),
            tx: None,
            rx: None,
            aux_rx: None,
            plugin_rx: None,
            smart_rx: None,
            pythons: Vec::new(),
            python_rx: None,
            python_scanned: false,
            need_scan_python: false,
            need_pick_python: false,
            log_lines,
            log_open: true,
            log_height: 240.0,
            auto_scroll: true,
            jump_to_error: None,
            proc_lines: 0,
            tab: 0,
            plugin_groups: None,
            plugin_auto: false,
            nuitka_ver: String::new(),
            need_plugin_refresh: false,
            status_text: "就绪".into(),
            status_level: StatusLevel::Normal,
            status_timer: None,
            anim_start: Instant::now(),
            popup: None,
            popup_confirm_close: false,
            allow_close: false,
            env_nuitka_fix: String::new(),
            need_start: false,
            need_cancel: false,
            need_save: false,
            need_env_check: false,
            need_nuitka_fix: false,
            need_smart_plugins: false,
            need_browse_script: false,
            need_browse_output_dir: false,
            need_browse_icon: false,
            need_add_data_dir: false,
            need_add_data_file: false,
        }
    }

    fn pal(&self) -> &'static Palette {
        theme::palette(&self.theme)
    }

    /// 日志里最后一条实际的打包命令 (便于用户复制到终端重跑)
    fn last_command(&self) -> Option<String> {
        self.log_lines
            .iter()
            .rev()
            .find(|(l, lv)| matches!(lv, LogLevel::Cmd) && l.contains("-m nuitka"))
            .map(|(l, _)| l.clone())
    }

    // ============= 文件选择 =============

    fn browse_script(&mut self) {
        let mut dlg = rfd::FileDialog::new()
            .set_title("选择主脚本")
            .add_filter("Python 脚本", &["py"]);
        let cur = self.cfg.script.trim();
        if !cur.is_empty() {
            if let Some(dir) = std::path::Path::new(cur).parent() {
                if dir.is_dir() {
                    dlg = dlg.set_directory(dir);
                }
            }
        }
        let Some(path) = dlg.pick_file() else { return };
        if let Some(parent) = path.parent() {
            self.cfg.output_dir = parent.to_string_lossy().to_string();
        }
        if let Some(stem) = path.file_stem() {
            self.cfg.output_filename = stem.to_string_lossy().to_string();
        }
        self.cfg.script = path.to_string_lossy().to_string();
    }

    fn browse_output_dir(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("选择输出目录");
        let cur = self.cfg.output_dir.trim();
        if !cur.is_empty() && std::path::Path::new(cur).is_dir() {
            dlg = dlg.set_directory(cur);
        }
        if let Some(path) = dlg.pick_folder() {
            self.cfg.output_dir = path.to_string_lossy().to_string();
        }
    }

    /// 选择程序图标 (Windows 用 .ico, Linux 用 .png)
    fn browse_icon(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("选择图标文件");
        #[cfg(windows)]
        {
            dlg = dlg.add_filter("图标文件", &["ico"]);
        }
        #[cfg(not(windows))]
        {
            dlg = dlg.add_filter("图标文件", &["png"]);
        }
        // 优先定位到当前图标目录, 否则定位到主脚本目录
        let cur = if self.cfg.icon.trim().is_empty() {
            std::path::Path::new(self.cfg.script.trim()).parent()
        } else {
            std::path::Path::new(self.cfg.icon.trim()).parent()
        };
        if let Some(dir) = cur.filter(|p| p.is_dir()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(path) = dlg.pick_file() {
            self.cfg.icon = path.to_string_lossy().to_string();
        }
    }

    /// 添加数据目录: 选磁盘目录, 程序内路径按主脚本所在目录计算
    fn add_data_dir(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("选择要打包进程序的数据目录");
        if let Some(dir) = std::path::Path::new(self.cfg.script.trim()).parent() {
            if dir.is_dir() {
                dlg = dlg.set_directory(dir);
            }
        }
        let Some(dir) = dlg.pick_folder() else { return };
        let src = dir.to_string_lossy().into_owned();
        let entry = format!("{src}={}", self.program_dest(&dir, true));
        if !self.cfg.data_dirs.iter().any(|x| x == &entry) {
            self.cfg.data_dirs.push(entry);
        }
    }

    /// 添加数据文件: 选磁盘文件, 程序内路径按主脚本所在目录计算
    fn add_data_file(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("选择要打包进程序的数据文件");
        if let Some(dir) = std::path::Path::new(self.cfg.script.trim()).parent() {
            if dir.is_dir() {
                dlg = dlg.set_directory(dir);
            }
        }
        let Some(file) = dlg.pick_file() else { return };
        let src = file.to_string_lossy().into_owned();
        let entry = format!("{src}={}", self.program_dest(&file, false));
        if !self.cfg.data_files.iter().any(|x| x == &entry) {
            self.cfg.data_files.push(entry);
        }
    }

    /// 程序内路径: 以主脚本所在目录为根, 保留选中的子目录层级
    fn program_dest(&self, picked: &std::path::Path, is_dir: bool) -> String {
        let sep = std::path::MAIN_SEPARATOR;
        let name = picked
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| {
                if is_dir {
                    "data".into()
                } else {
                    "data.bin".into()
                }
            });
        let fallback = || {
            if is_dir {
                format!(".{sep}{name}{sep}")
            } else {
                format!(".{sep}{name}")
            }
        };
        let script = self.cfg.script.trim();
        if script.is_empty() {
            return fallback();
        }
        let Some(base) = std::path::Path::new(script).parent() else {
            return fallback();
        };
        if base.as_os_str().is_empty() {
            return fallback();
        }
        let Some(rel) = relative_path_ci(base, picked) else {
            return fallback();
        };
        let sep_str = sep.to_string();
        let rel = rel.to_string_lossy().replace('/', &sep_str);
        if rel.is_empty() {
            // 选中的就是脚本目录本身 -> 放到程序根目录
            ".".into()
        } else if is_dir {
            format!(".{sep}{rel}{sep}")
        } else {
            format!(".{sep}{rel}")
        }
    }

    // ============= 构建控制 =============

    fn start_build(&mut self) {
        if self.building {
            return;
        }

        // 开始前校验 (app.py _start_build): 未填主脚本时默认 main.py
        if self.cfg.script.trim().is_empty() {
            self.cfg.script = "main.py".into();
        }
        let script = self.cfg.script.trim().to_string();
        if !std::path::Path::new(&script).is_file() {
            self.popup = Some(("错误".into(), format!("脚本文件不存在:\n{script}")));
            return;
        }
        if !script.to_lowercase().ends_with(".py") {
            self.popup = Some(("提示".into(), "请选择 .py 脚本文件。".into()));
            return;
        }
        // 输出默认值: 脚本所在目录 + 脚本名 (去 .py), 仅空值时补
        if self.cfg.output_dir.trim().is_empty() {
            if let Some(parent) = std::path::Path::new(&script).parent() {
                if !parent.as_os_str().is_empty() {
                    self.cfg.output_dir = parent.to_string_lossy().to_string();
                }
            }
        }
        if self.cfg.output_filename.trim().is_empty() {
            if let Some(stem) = std::path::Path::new(&script).file_stem() {
                self.cfg.output_filename = stem.to_string_lossy().to_string();
            }
        }
        let icon = self.cfg.icon.trim().to_string();
        if !icon.is_empty() {
            if !std::path::Path::new(&icon).is_file() {
                self.popup = Some((
                    "错误".into(),
                    format!(
                        "图标文件不存在:\n{icon}\n\n请到「基本选项」→ 图标, 重新选择有效图标文件"
                    ),
                ));
                return;
            }
            if cfg!(windows) && !icon.to_lowercase().ends_with(".ico") {
                self.popup = Some((
                    "提示".into(),
                    "Windows 平台建议使用 .ico 格式图标 (含多种尺寸)。\n\
                     当前选择非 .ico 文件, Nuitka 只会把它作为数据文件打进去, 不会嵌入 PE 图标。"
                        .into(),
                ));
            }
        }

        self.stop.store(false, Ordering::Relaxed);
        let (tx, rx) = crossbeam_channel::unbounded::<LogMsg>();
        self.tx = Some(tx.clone());
        self.rx = Some(rx);
        self.building = true;
        // 三体动画重新计时 (setRunning(true) → elapsed.restart())
        self.anim_start = Instant::now();
        self.log_lines.clear();
        self.log_open = true;
        self.auto_scroll = true;
        self.jump_to_error = None;
        self.proc_lines = 0;
        self.status_text = "正在处理, 请稍候...".into();
        self.status_level = StatusLevel::Normal;
        self.status_timer = None;
        let _ = config::save_config(&self.cfg);
        self.log_lines
            .push(("========== 开始打包 ==========".into(), LogLevel::Cmd));

        // 拼接命令前检测附加参数重复, 命中则弹窗提示
        let dup_issues = builder::analyze_duplicate_extra_args(&self.cfg.extra_args);
        if !dup_issues.is_empty() {
            self.log_lines
                .push(("========== 附加参数检查 ==========".into(), LogLevel::Warn));
            let mut body = vec![
                "检测到附加参数中存在重复 (Nuitka 对多数参数只取最后一个, 重复设置可能不符合预期):"
                    .to_string(),
                String::new(),
            ];
            for it in &dup_issues {
                let line = format!(
                    "• {} 出现 {} 次: {}",
                    it.flag,
                    it.count,
                    it.forms.join("  |  ")
                );
                self.log_lines.push((line.clone(), LogLevel::Warn));
                body.push(line);
            }
            body.push(String::new());
            body.push(
                "提示: --include-package / --enable-plugin 等本身可重复的参数不会告警; \
                 其余参数请删除多余项, 或改用界面控件设置。"
                    .to_string(),
            );
            self.popup = Some(("附加参数重复".into(), body.join("\n")));
        }

        let bcfg = self.cfg_to_build();
        let stop_clone = self.stop.clone();
        thread::spawn(move || run_build(bcfg, tx, stop_clone));
    }

    fn cancel_build(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.status_text = "正在取消...".into();
    }

    fn start_env_check(&mut self) {
        // 同一时间只允许一个辅助任务占用 aux 通道 (打包中或环境检查/安装中)
        if self.building || self.aux_rx.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::unbounded::<LogMsg>();
        self.aux_rx = Some(rx);
        self.log_open = true;
        self.auto_scroll = true;
        self.status_text = "正在检查环境...".into();
        self.status_level = StatusLevel::Normal;
        self.log_lines
            .push(("========== 环境检查 ==========".into(), LogLevel::Cmd));

        thread::spawn(move || {
            let items = deps::run_env_check();
            // 依据 Nuitka 检查项决定是否显示「安装/升级 Nuitka」按钮
            let state = match items.iter().find(|i| i.name == "Nuitka") {
                Some(i) if i.status == "error" => 1u8,
                Some(i) if i.status == "warn" => 2u8,
                _ => 0u8,
            };
            for item in items {
                let msg = match item.status.as_str() {
                    "ok" => LogMsg::Ok(format!("{}: {}", item.name, item.detail)),
                    "warn" => LogMsg::Warn(format!("{}: {}", item.name, item.detail)),
                    _ => LogMsg::Error(format!("{}: {}", item.name, item.detail)),
                };
                let _ = tx.send(msg);
                if !item.hint.is_empty() {
                    let _ = tx.send(LogMsg::Warn(format!("  建议: {}", item.hint)));
                }
            }
            let _ = tx.send(LogMsg::NuitkaState(state));
            let _ = tx.send(LogMsg::AuxDone);
        });
    }

    /// 一键安装/升级 Nuitka (app.py _fix_nuitka)
    fn start_nuitka_fix(&mut self) {
        if self.building {
            self.popup = Some(("提示".into(), "正在打包中, 请稍后再试。".into()));
            return;
        }
        // 辅助任务同一时间只跑一个, 避免冲掉 aux 通道
        if self.aux_rx.is_some() {
            return;
        }
        // 复用与打包相同的取消标志, 新一轮任务开始前必须复位
        self.stop.store(false, Ordering::Relaxed);
        let upgrade = self.env_nuitka_fix == "upgrade";
        let label = if upgrade {
            "升级 Nuitka"
        } else {
            "安装 Nuitka"
        };
        let (tx, rx) = crossbeam_channel::unbounded::<LogMsg>();
        self.aux_rx = Some(rx);
        self.log_open = true;
        self.auto_scroll = true;
        self.status_text = format!("{label}中...");
        self.status_level = StatusLevel::Normal;
        self.log_lines
            .push((format!("========== {label} =========="), LogLevel::Cmd));

        let stop = self.stop.clone();
        thread::spawn(move || {
            let code = deps::install_nuitka(upgrade, &tx, stop);
            let short = if upgrade { "升级" } else { "安装" };
            match code {
                0 => {
                    let _ = tx.send(LogMsg::Ok(format!(
                        "[Nuitka {short}] 成功 ✔ 自动重新做环境检查..."
                    )));
                }
                -2 => {
                    let _ = tx.send(LogMsg::Warn(format!("[Nuitka {short}] 已取消")));
                }
                c => {
                    let _ = tx.send(LogMsg::Error(format!(
                        "[Nuitka {short}] 失败 (退出码 {c}), 请检查网络/权限后重试"
                    )));
                }
            }
            let _ = tx.send(LogMsg::NuitkaFixDone(code));
            let _ = tx.send(LogMsg::AuxDone);
        });
    }

    /// 分析主脚本 import, 自动勾选匹配的插件 (app.py _smart_toggle_plugins)
    /// AST 分析需要起 python 子进程, 一律放后台线程, 不卡主界面
    fn smart_toggle_plugins(&mut self) {
        let script = self.cfg.script.trim().to_string();
        if script.is_empty() {
            self.popup = Some((
                "智能勾选".into(),
                "请先在顶部选择主脚本 (.py 文件), 再点智能勾选".into(),
            ));
            return;
        }
        if !std::path::Path::new(&script).is_file() {
            self.popup = Some((
                "智能勾选".into(),
                format!("主脚本文件不存在:\n{script}\n\n请重新选择后重试"),
            ));
            return;
        }

        let base = std::path::Path::new(&script)
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| script.clone());
        self.log_open = true;
        self.auto_scroll = true;
        self.log_lines
            .push(("========== 智能勾选 ==========".into(), LogLevel::Cmd));
        self.log_lines
            .push((format!("主脚本: {base}"), LogLevel::Line));
        self.status_text = "正在分析主脚本 import...".into();
        self.status_level = StatusLevel::Normal;

        let (tx, rx) = crossbeam_channel::unbounded::<Vec<String>>();
        self.smart_rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(deps::analyze_script_imports(&script));
        });
    }

    /// AST 分析结果返回: 映射为插件并写回勾选状态
    fn apply_smart_plugins(&mut self, modules: Vec<String>) {
        // 再映射插件; 只处理插件页签真实存在的项, 已从当前 Nuitka 移除的插件直接舍弃
        let suggested = deps::plugins_from_modules(&modules);
        self.ensure_plugin_groups();
        let known_names: std::collections::HashSet<String> = self
            .plugin_groups
            .as_ref()
            .map(|groups| {
                groups
                    .iter()
                    .flat_map(|(_, items)| items.iter().map(|(n, _)| n.clone()))
                    .collect()
            })
            .unwrap_or_else(|| {
                // 插件扫描还没回来时先按内置列表判断
                PLUGIN_GROUPS
                    .iter()
                    .flat_map(|(_, items)| items.iter().map(|(n, _)| n.to_string()))
                    .collect()
            });
        let mut newly: Vec<String> = Vec::new();
        let mut already: Vec<String> = Vec::new();
        for name in suggested.into_iter().filter(|n| known_names.contains(n)) {
            if self.cfg.plugins.iter().any(|x| x == &name) {
                already.push(name);
            } else {
                self.cfg.plugins.push(name.clone());
                newly.push(name);
            }
        }

        if !self.building {
            self.status_text = "就绪".into();
            self.status_level = StatusLevel::Normal;
        }
        self.log_lines.push((
            format!(
                "检测到顶级 import ({} 个): {}",
                modules.len(),
                if modules.is_empty() {
                    "(无)".to_string()
                } else {
                    modules.join(", ")
                }
            ),
            LogLevel::Line,
        ));
        if !newly.is_empty() {
            self.log_lines.push((
                format!("新增勾选 {} 个插件: {}", newly.len(), newly.join(", ")),
                LogLevel::Ok,
            ));
        }
        if !already.is_empty() {
            self.log_lines.push((
                format!(
                    "已勾选 {} 个插件 (保持不变): {}",
                    already.len(),
                    already.join(", ")
                ),
                LogLevel::Line,
            ));
        }
        if newly.is_empty() && already.is_empty() {
            self.log_lines.push((
                "未匹配到任何 Nuitka 插件".into(),
                LogLevel::Warn,
            ));
        }

        let mut body = vec!["智能勾选完成".to_string(), String::new()];
        if !newly.is_empty() {
            body.push(format!("本次新增勾选: {}", newly.join(", ")));
        }
        if !already.is_empty() {
            body.push(format!("已勾选 (保持): {}", already.join(", ")));
        }
        if newly.is_empty() && already.is_empty() {
            body.push("未匹配到可自动勾选的插件".into());
        }
        self.popup = Some(("智能勾选".into(), body.join("\n")));
    }

    fn preview_command(&mut self) {
        let (cmd, blocked) = builder::build_command(&self.cfg_to_build());
        self.log_open = true;
        self.auto_scroll = true;
        if cmd.is_empty() {
            self.log_lines.push((
                "找不到可用的 Python 解释器(需已安装 Nuitka)".into(),
                LogLevel::Error,
            ));
            return;
        }
        if !blocked.is_empty() {
            self.log_lines.push((
                format!(
                    "已忽略 UI 已管控的高级参数: {} (请使用表单对应字段)",
                    blocked.join(", ")
                ),
                LogLevel::Warn,
            ));
        }
        self.log_lines
            .push(("========== 命令预览 ==========".into(), LogLevel::Cmd));
        self.log_lines.push((cmd.join(" "), LogLevel::Cmd));
        self.log_lines.push((
            "(仅预览, 未执行; 执行完整构建请点击「开始打包」)".into(),
            LogLevel::Cmd,
        ));
    }

    // ============= 日志轮询 =============

    fn poll_logs(&mut self) {
        if let Some(rx) = self.rx.clone() {
            while let Ok(msg) = rx.try_recv() {
                self.handle_msg(msg);
                // Done 之后通道已关闭, 不再继续消费
                if self.rx.is_none() {
                    break;
                }
            }
        }
        if let Some(rx) = self.aux_rx.clone() {
            while let Ok(msg) = rx.try_recv() {
                self.handle_msg(msg);
                if self.aux_rx.is_none() {
                    break;
                }
            }
        }
        // 后台智能勾选结果 (AST 分析)
        if let Some(rx) = self.smart_rx.clone() {
            if let Ok(modules) = rx.try_recv() {
                self.smart_rx = None;
                self.apply_smart_plugins(modules);
            }
        }
        // 解释器扫描结果
        if let Some(rx) = self.python_rx.clone() {
            if let Ok(list) = rx.try_recv() {
                self.python_rx = None;
                self.python_scanned = true;
                self.pythons = list;
            }
        }
        if self.log_lines.len() > 4000 {
            let drop_n = self.log_lines.len() - 4000;
            self.log_lines.drain(0..drop_n);
        }
    }

    fn handle_msg(&mut self, msg: LogMsg) {
        match msg {
            LogMsg::Cmd(s) => {
                self.proc_lines += 1;
                self.log_lines.push((s, LogLevel::Cmd));
            }
            LogMsg::Line(s) => {
                self.proc_lines += 1;
                // 行级智能分级: stdout 里的 FATAL/ERROR/WARNING 自动上色
                let level = match diagnose::classify_line(&s) {
                    LineKind::Error => LogLevel::Error,
                    LineKind::Warn => LogLevel::Warn,
                    LineKind::Normal => LogLevel::Line,
                };
                // 阶段关键字 → 状态文字 + 进度百分比
                if let Some((label, pct)) = diagnose::progress_for_line(&s) {
                    self.status_text = format!("{label} ({pct}%)");
                }
                self.log_lines.push((s, level));
            }
            LogMsg::Warn(s) => {
                self.proc_lines += 1;
                self.log_lines.push((s, LogLevel::Warn));
            }
            LogMsg::Ok(s) => {
                self.proc_lines += 1;
                self.log_lines.push((s, LogLevel::Ok));
            }
            LogMsg::Error(s) => {
                self.proc_lines += 1;
                self.log_lines.push((s, LogLevel::Error));
            }
            LogMsg::MinGWDone(code) => {
                self.log_lines.push((
                    format!("MinGW64 下载流程结束 (退出码 {code})"),
                    LogLevel::Cmd,
                ));
            }
            // 环境检查结果: 决定是否显示「安装/升级 Nuitka」按钮
            LogMsg::NuitkaState(state) => {
                self.env_nuitka_fix = match state {
                    1 => "install".into(),
                    2 => "upgrade".into(),
                    _ => String::new(),
                };
            }
            LogMsg::NuitkaFixDone(code) => {
                if code == 0 {
                    // 成功后自动重新做环境检查
                    self.need_env_check = true;
                    // Nuitka 版本可能已变化, 重新扫描插件列表
                    self.need_plugin_refresh = true;
                }
            }
            LogMsg::AuxDone => {
                self.aux_rx = None;
                if !self.building {
                    self.status_text = "就绪".into();
                    self.status_level = StatusLevel::Normal;
                }
            }
            LogMsg::Done(code) => {
                self.building = false;
                self.tx = None;
                self.rx = None;
                self.on_task_done(code);
            }
        }
    }

    // ============= 任务结束处理 =============

    fn on_task_done(&mut self, code: i32) {
        if code == 0 {
            self.status_text = "打包完成".into();
            self.status_level = StatusLevel::Success;
            self.status_timer = Some(Instant::now());
            self.log_lines
                .push(("========== 打包成功 ==========".into(), LogLevel::Ok));
            self.popup = Some(("完成".into(), "打包成功! 产物已生成到输出目录".into()));
        } else if code == -2 {
            self.status_text = "已取消".into();
            self.status_level = StatusLevel::Normal;
            self.status_timer = None;
            self.log_lines
                .push(("========== 已取消 ==========".into(), LogLevel::Error));
        } else {
            self.status_text = "打包失败".into();
            self.status_level = StatusLevel::Error;
            self.status_timer = None;
            self.log_lines.push((
                format!("========== 打包失败 (退出码 {code}) =========="),
                LogLevel::Error,
            ));
            self.log_lines.push((
                format!("退出码 {code}: {}", diagnose::exit_code_hint(code)),
                LogLevel::Warn,
            ));

            // 判断是否只捕获到极少输出 (Nuitka 启动阶段就退出)
            let captured = self.proc_lines;
            if captured <= 3 {
                self.log_lines.push((
                    format!("仅捕获到 {captured} 行 Nuitka 输出, 疑似在启动阶段就退出了"),
                    LogLevel::Warn,
                ));
                self.log_lines.push((
                    "常见原因: 依赖下载失败 / 网络代理 / 杀毒软件拦截 / 缓存目录无写权限 / 磁盘空间不足"
                        .into(),
                    LogLevel::Warn,
                ));
                if let Some(cmd) = self.last_command() {
                    self.log_lines.push((
                        "可在终端手动执行以下命令查看完整报错:".into(),
                        LogLevel::Warn,
                    ));
                    self.log_lines.push((cmd, LogLevel::Cmd));
                }
            }

            let full_text: String = self
                .log_lines
                .iter()
                .map(|(l, _)| l.as_str())
                .collect::<Vec<_>>()
                .join("\n");

            // 自动跳转到第一条 FATAL/ERROR 行, 便于定位
            if let Some(idx) = diagnose::first_error_index(
                &self
                    .log_lines
                    .iter()
                    .map(|(l, _)| l.clone())
                    .collect::<Vec<_>>(),
            ) {
                self.jump_to_error = Some(idx);
                self.auto_scroll = false;
                self.status_text = format!("打包失败 (首个错误在第 {} 行)", idx + 1);
            }

            // 从日志中自动诊断失败原因, 给出针对性提示
            #[allow(unused_mut)]
            let mut findings = diagnose::analyze_failure(&full_text);
            // 补充: 新版 Python 需要 MSVC 但未找到 (app.py 同款兜底, 仅 Windows)
            #[cfg(windows)]
            if deps::python_requires_msvc()
                && deps::find_msvc().is_empty()
                && !findings.iter().any(|(t, _)| t.contains("MSVC"))
            {
                findings.push((
                    "缺少 MSVC 编译器".into(),
                    "安装 Microsoft C++ Build Tools: winget install Microsoft.VisualStudio.2022.BuildTools"
                        .into(),
                ));
            }
            for (title, fix) in findings.iter().take(3) {
                self.log_lines
                    .push((format!("诊断: {title}"), LogLevel::Error));
                self.log_lines
                    .push((format!("建议: {fix}"), LogLevel::Warn));
            }
            if findings.is_empty() {
                self.log_lines.push((
                    "未能识别具体原因, 请查看上方日志中的 FATAL/ERROR 行".into(),
                    LogLevel::Warn,
                ));
            }

            // 从日志中提取实际 File 相关错误片段 (Python traceback / C 编译错误)
            let snippets = diagnose::extract_error_snippets(&full_text);
            for snip in &snippets {
                self.log_lines
                    .push((format!("文件错误: {snip}"), LogLevel::Error));
            }

            // 打包失败弹窗 (QMessageBox.critical)
            let mut body = vec![
                format!("打包失败 (退出码 {code})。"),
                format!("退出码说明: {}", diagnose::exit_code_hint(code)),
                String::new(),
            ];
            for (title, fix) in findings.iter().take(2) {
                body.push(format!("• {title}"));
                body.push(format!("  建议: {fix}"));
            }
            if findings.is_empty() {
                body.push("未识别到具体原因, 请查看日志中的错误信息。".into());
            }
            if !snippets.is_empty() {
                body.push(String::new());
                body.push("— 日志中提取的错误片段 —".into());
                for snip in &snippets {
                    body.push(format!("  {}", snip.trim()));
                }
            }
            self.popup = Some(("打包失败".into(), body.join("\n")));
        }
    }

    fn cfg_to_build(&self) -> BuildConfig {
        BuildConfig {
            script: self.cfg.script.clone(),
            output_dir: self.cfg.output_dir.clone(),
            output_filename: self.cfg.output_filename.clone(),
            mode: self.cfg.mode.clone(),
            console: self.cfg.console,
            icon: self.cfg.icon.clone(),
            plugins: self.cfg.plugins.clone(),
            lto: self.cfg.lto.clone(),
            jobs: self.cfg.jobs,
            remove_output: self.cfg.remove_output,
            data_dirs: self.cfg.data_dirs.clone(),
            data_files: self.cfg.data_files.clone(),
            include_packages: self.cfg.include_packages.clone(),
            include_modules: self.cfg.include_modules.clone(),
            exclude_modules: self.cfg.exclude_modules.clone(),
            company_name: self.cfg.company_name.clone(),
            product_name: self.cfg.product_name.clone(),
            file_version: self.cfg.file_version.clone(),
            product_version: self.cfg.product_version.clone(),
            file_description: self.cfg.file_description.clone(),
            copyright: self.cfg.copyright.clone(),
            extra_args: self.cfg.extra_args.clone(),
        }
    }

    // ============= 主渲染 =============
    // menuBar(top) / bottom_bar(bottom) / log_panel(bottom, 固定高度) / CentralPanel

    fn render(&mut self, ctx: &egui::Context) {
        let p = self.pal();

        egui::TopBottomPanel::top("menu_bar")
            .frame(
                egui::Frame::default()
                    .fill(p.win_bg)
                    .inner_margin(Margin::symmetric(6i8, 2i8)),
            )
            .show(ctx, |ui| {
                self.render_menu_bar(ui);
            });

        egui::TopBottomPanel::bottom("bottom_bar")
            .frame(egui::Frame::default().fill(p.win_bg))
            .show(ctx, |ui| {
                egui::Frame::default()
                    .inner_margin(Margin::symmetric(12i8, 8i8))
                    .show(ui, |ui| {
                        self.render_bottom_bar(ui);
                    });
            });

        // 日志面板用 exact_height 固定高度, 内容/滚动不改面板高度;
        // 拖动只改 self.log_height (面板内拖动条)
        let screen_h = ctx.content_rect().height();
        let max_h = (screen_h * 0.7).max(120.0);
        let log_h = if self.log_open {
            self.log_height.min(max_h)
        } else {
            32.0
        };
        egui::TopBottomPanel::bottom("log_panel")
            .exact_height(log_h)
            .frame(egui::Frame::default().fill(p.win_bg))
            .show(ctx, |ui| {
                egui::Frame::default()
                    .inner_margin(Margin::symmetric(12i8, 2i8))
                    .show(ui, |ui| {
                        self.render_log_panel(ui);
                    });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(p.win_bg))
            .show(ctx, |ui| {
                egui::Frame::default()
                    .inner_margin(Margin::symmetric(12i8, 8i8))
                    .show(ui, |ui| {
                        self.render_project_group(ui);
                        ui.add_space(10.0);
                        self.render_tabs(ui);
                    });
            });

        self.render_popup(ctx);

        if self.need_start {
            self.start_build();
            self.need_start = false;
        }
        if self.need_cancel {
            self.cancel_build();
            self.need_cancel = false;
        }
        if self.need_browse_script {
            self.browse_script();
            self.need_browse_script = false;
        }
        if self.need_browse_output_dir {
            self.browse_output_dir();
            self.need_browse_output_dir = false;
        }
        if self.need_browse_icon {
            self.browse_icon();
            self.need_browse_icon = false;
        }
        if self.need_add_data_dir {
            self.add_data_dir();
            self.need_add_data_dir = false;
        }
        if self.need_add_data_file {
            self.add_data_file();
            self.need_add_data_file = false;
        }
        if self.need_save {
            let _ = config::save_config(&self.cfg);
            self.need_save = false;
        }
        if self.need_env_check {
            self.start_env_check();
            self.need_env_check = false;
        }
        if self.need_nuitka_fix {
            self.start_nuitka_fix();
            self.need_nuitka_fix = false;
        }
        if self.need_smart_plugins {
            self.smart_toggle_plugins();
            self.need_smart_plugins = false;
        }
        if self.need_scan_python {
            self.start_python_scan();
            self.need_scan_python = false;
        }
        if self.need_pick_python {
            self.pick_python();
            self.need_pick_python = false;
        }
        if self.need_plugin_refresh {
            // 下次进入插件页签时重新扫描 (Nuitka 升级/安装后)
            self.plugin_groups = None;
            self.plugin_rx = None;
            self.need_plugin_refresh = false;
        }
    }

    // ============= 菜单栏 (文件 / 视图 / 帮助) =============

    fn render_menu_bar(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(RichText::new("文件").color(p.menu_text), |ui| {
                if ui.button("保存配置").clicked() {
                    self.need_save = true;
                    ui.close();
                }
                if ui.button("加载配置").clicked() {
                    let loaded = config::load_config_checked();
                    self.cfg = loaded.cfg;
                    self.theme = self.cfg.theme.clone();
                    // 配置里的解释器同样要同步到全局, 否则打包仍用旧解释器
                    builder::set_python_override(if self.cfg.python.trim().is_empty() {
                        None
                    } else {
                        Some(std::path::PathBuf::from(self.cfg.python.trim()))
                    });
                    self.pythons.clear();
                    self.python_scanned = false;
                    if let Some(w) = loaded.warning {
                        self.log_lines.push((w, LogLevel::Warn));
                    }
                    ui.close();
                }
                ui.separator();
                if ui.button("退出").clicked() {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    ui.close();
                }
            });
            ui.menu_button(RichText::new("视图").color(p.menu_text), |ui| {
                let light = self.theme == "light";
                let dark = self.theme == "dark";
                if ui.selectable_label(light, "亮色模式").clicked() {
                    self.theme = "light".into();
                    self.cfg.theme = "light".into();
                    self.need_save = true;
                    ui.close();
                }
                if ui.selectable_label(dark, "暗色模式").clicked() {
                    self.theme = "dark".into();
                    self.cfg.theme = "dark".into();
                    self.need_save = true;
                    ui.close();
                }
            });
            ui.menu_button(RichText::new("帮助").color(p.menu_text), |ui| {
                if ui.button("关于 NuitkaGUI").clicked() {
                    self.popup = Some(("本程序".into(),
                        "
                         基于Rust重写的打包工具,更快，更轻，更安全\n\
                         依赖: pip install nuitka\n\n\
                         作者：(Github)cc-Infiltrations \n\n\
                         "
                            .into(),
                    ));
                    ui.close();
                }
            });
        });
    }

    // ============= 项目组 =============

    fn render_project_group(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        group_box(ui, p, "项目", |ui| {
            // 按行布局 (4 行), 标签列固定宽度, 输入框按剩余宽度铺满,
            // 与 Qt 的 QGridLayout + 拉伸列保持一致
            ui.spacing_mut().item_spacing.x = 8.0;

            const LABEL_W: f32 = 92.0;
            const BROWSE_W: f32 = 70.0;
            const ROW_H: f32 = 24.0;
            let total = ui.available_width();
            let input_w = (total - LABEL_W - BROWSE_W - 16.0).max(160.0);

            ui.horizontal(|ui| {
                self.lbl(ui, "主脚本:");
                ui.add_sized(
                    [input_w, ROW_H],
                    egui::TextEdit::singleline(&mut self.cfg.script),
                );
                if self.secondary_btn(ui, "浏览...").clicked() {
                    self.need_browse_script = true;
                }
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                self.lbl(ui, "输出目录:");
                ui.add_sized(
                    [input_w, ROW_H],
                    egui::TextEdit::singleline(&mut self.cfg.output_dir),
                );
                if self.secondary_btn(ui, "浏览...").clicked() {
                    self.need_browse_output_dir = true;
                }
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                self.lbl(ui, "输出文件名:");
                let combo_w = 150.0;
                let mode_label_w = 64.0;
                // 一行共 4 个间距 (8*4) + 显式 12px 间隔, 都要从宽度里扣掉
                let name_w = (total - LABEL_W - 32.0 - 12.0 - mode_label_w - combo_w).max(120.0);
                ui.add_sized(
                    [name_w, ROW_H],
                    egui::TextEdit::singleline(&mut self.cfg.output_filename),
                );
                ui.add_space(12.0);
                ui.label(RichText::new("打包模式:").color(p.label));
                egui::ComboBox::from_id_salt("mode_combo")
                    .width(combo_w)
                    .selected_text(match self.cfg.mode.as_str() {
                        "onefile" => "单文件打包",
                        "onedir" => "单目录打包",
                        "module" => "打包为模块",
                        _ => "单文件打包",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut self.cfg.mode,
                            "onefile".to_string(),
                            "单文件打包 (--onefile)",
                        );
                        ui.selectable_value(
                            &mut self.cfg.mode,
                            "onedir".to_string(),
                            "单目录打包 (--standalone)",
                        );
                        ui.selectable_value(
                            &mut self.cfg.mode,
                            "module".to_string(),
                            "打包为模块 (--module)",
                        );
                    });
            });
            ui.add_space(6.0);

            ui.horizontal(|ui| {
                self.lbl(ui, "控制台:");
                ui.radio_value(&mut self.cfg.console, true, "保留控制台");
                ui.radio_value(&mut self.cfg.console, false, "隐藏控制台");
            });
        });
    }

    // ============= Tab 区 =============

    fn render_tabs(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();

        // QTabBar: 未选 #eef1f5 / 选中 #ffffff, 顶部圆角 6px, 间距 2px
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, label) in TAB_SPECS.iter().enumerate() {
                let selected = i == self.tab;
                let mut text =
                    RichText::new(*label).color(if selected { p.tab_sel_text } else { p.tab_text });
                if selected {
                    text = text.strong();
                }
                let btn = egui::Button::new(text)
                    .fill(if selected { p.tab_sel_bg } else { p.tab_bg })
                    .stroke(if selected {
                        Stroke::NONE
                    } else {
                        Stroke::new(1.0_f32, p.tab_border)
                    })
                    .corner_radius(CornerRadius {
                        nw: 6,
                        ne: 6,
                        sw: 0,
                        se: 0,
                    })
                    .min_size(egui::vec2(98.0, 30.0));
                if ui.add(btn).clicked() {
                    self.tab = i;
                }
            }
        });

        ui.add_space(-1.0); // pane 上边缘盖住 tab 底边 (QSS top:-1px)

        egui::Frame::default()
            .fill(p.pane_bg)
            .stroke(Stroke::new(1.0_f32, p.pane_border))
            .corner_radius(CornerRadius::same(8u8))
            .inner_margin(Margin::symmetric(16i8, 14i8))
            .show(ui, |ui| {
                let available = ui.available_height();
                ScrollArea::vertical()
                    .id_salt("tab_pane_scroll")
                    .max_height(available)
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        0 => self.render_basic_tab(ui),
                        1 => self.render_plugin_tab(ui),
                        2 => self.render_data_tab(ui),
                        3 => self.render_meta_tab(ui),
                        4 => self.render_advanced_tab(ui),
                        5 => self.render_python_tab(ui),
                        _ => {}
                    });
            });
    }

    // ---- Tab 0: 基本选项 ----

    fn render_basic_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let icon_label = if cfg!(windows) {
                "图标 (.ico):"
            } else {
                "图标 (.png):"
            };
            ui.label(RichText::new(icon_label).color(p.label));
            // 输入框必须显式算宽, 用 INFINITY 会把右侧按钮挤到屏幕外
            let input_w = (ui.available_width() - 70.0 - 8.0).max(120.0);
            ui.add_sized(
                [input_w, 24.0],
                egui::TextEdit::singleline(&mut self.cfg.icon),
            );
            if self.secondary_btn(ui, "浏览...").clicked() {
                self.need_browse_icon = true;
            }
        });
        ui.add_space(10.0);

        group_box(ui, p, "优化与构建选项", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("LTO:").color(p.label));
                egui::ComboBox::from_id_salt("lto_combo")
                    // 固定宽度: 切换选项时不推挤右边的"并行任务数"
                    .width(110.0)
                    .selected_text(match self.cfg.lto.as_str() {
                        "auto" => "自动 (默认)",
                        "yes" => "开启 LTO",
                        "no" => "关闭 LTO",
                        _ => "自动 (默认)",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.cfg.lto, "auto".to_string(), "自动 (默认)");
                        ui.selectable_value(&mut self.cfg.lto, "yes".to_string(), "开启 LTO");
                        ui.selectable_value(&mut self.cfg.lto, "no".to_string(), "关闭 LTO");
                    });
                ui.add_space(16.0);
                ui.label(RichText::new("并行任务数:").color(p.label));
                ui.add(
                    egui::DragValue::new(&mut self.cfg.jobs)
                        .range(1..=32)
                        .speed(1.0),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.cfg.remove_output, "清理旧构建缓存");
                ui.add_space(16.0);
                ui.label(
                    RichText::new("自动确认依赖下载已启用 (--assume-yes-for-downloads)")
                        .color(p.hint)
                        .small(),
                );
            });
        });
    }

    // ---- Tab 1: 插件 ----

    /// 运行时自动发现 Nuitka 实际安装的插件, 合并进内置分组 (app.py _build_plugin_tab)
    /// - 内置已知插件: 仅保留当前 Nuitka 里真实存在的
    /// - 内置之外的新插件: 归入「其他 (自动发现)」
    /// - 发现失败: 回退内置全量列表
    fn ensure_plugin_groups(&mut self) {
        if self.plugin_groups.is_some() {
            return;
        }
        // 首次进入插件页签: 起后台线程扫描, 界面先显示占位提示
        if self.plugin_rx.is_none() {
            self.start_plugin_scan();
            return;
        }
        let received = self.plugin_rx.as_ref().and_then(|rx| rx.try_recv().ok());
        if let Some((available, ver)) = received {
            self.plugin_rx = None;
            self.nuitka_ver = ver;
            self.apply_plugin_scan(available);
        }
    }

    /// 后台扫描 Nuitka 插件目录 + 版本号, 结果经 channel 回传
    fn start_plugin_scan(&mut self) {
        let (tx, rx) = crossbeam_channel::unbounded();
        self.plugin_rx = Some(rx);
        thread::spawn(move || {
            let available = deps::list_nuitka_plugins();
            let (ok, ver) = deps::check_nuitka();
            let ver = if ok && !ver.trim().is_empty() {
                ver
            } else {
                "未知版本".into()
            };
            let _ = tx.send((available, ver));
        });
    }

    /// 把扫描结果合并进内置分组
    fn apply_plugin_scan(&mut self, available: Vec<String>) {
        if available.is_empty() {
            let groups = PLUGIN_GROUPS
                .iter()
                .map(|(t, items)| {
                    (
                        t.to_string(),
                        items
                            .iter()
                            .map(|(n, d)| (n.to_string(), d.to_string()))
                            .collect::<Vec<_>>(),
                    )
                })
                .collect();
            self.plugin_auto = false;
            self.plugin_groups = Some(groups);
            return;
        }

        let avail: std::collections::HashSet<&str> = available.iter().map(|s| s.as_str()).collect();
        let known: std::collections::HashSet<&str> = PLUGIN_GROUPS
            .iter()
            .flat_map(|(_, items)| items.iter().map(|(n, _)| *n))
            .collect();

        let mut groups: Vec<(String, Vec<(String, String)>)> = Vec::new();
        for (title, items) in PLUGIN_GROUPS {
            let filtered: Vec<(String, String)> = items
                .iter()
                .filter(|(n, _)| avail.contains(*n))
                .map(|(n, d)| (n.to_string(), d.to_string()))
                .collect();
            if !filtered.is_empty() {
                groups.push((title.to_string(), filtered));
            }
        }
        let mut extra: Vec<String> = available
            .iter()
            .filter(|n| !known.contains(n.as_str()))
            .cloned()
            .collect();
        extra.sort();
        if !extra.is_empty() {
            groups.push((
                "其他 (自动发现)".into(),
                extra
                    .into_iter()
                    .map(|n| (n, "Nuitka 新增插件, 暂无说明".to_string()))
                    .collect(),
            ));
        }

        // 已移除的插件不再显示: 同步清理配置里的残留勾选, 避免构建时传入失效插件名
        self.cfg.plugins.retain(|p| avail.contains(p.as_str()));

        self.plugin_auto = true;
        self.plugin_groups = Some(groups);
    }

    fn render_plugin_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        self.ensure_plugin_groups();

        if self.plugin_groups.is_none() {
            // 后台扫描中, 先给占位提示, 不阻塞界面
            ui.label(RichText::new("正在后台发现 Nuitka 插件...").color(p.hint));
            ui.add_space(6.0);
            ui.label(
                RichText::new("首次进入插件页签会在后台扫描已安装的 Nuitka 插件, 稍候自动刷新。")
                    .color(p.hint)
                    .small(),
            );
            ui.ctx().request_repaint_after(Duration::from_millis(200));
            return;
        }

        let groups = self.plugin_groups.clone().unwrap_or_default();
        let total = groups.iter().map(|(_, items)| items.len()).sum::<usize>();
        let info = if self.plugin_auto {
            format!(
                "已自动发现 {total} 个插件 (Nuitka {})。Nuitka 升级新增的插件会自动出现在「其他」组, 已移除的插件不再显示。",
                self.nuitka_ver
            )
        } else {
            "未能自动发现插件 (未检测到 Nuitka 安装), 暂时显示内置列表; 安装 Nuitka 后重启本工具即切换为自动发现。"
                .to_string()
        };
        ui.label(RichText::new(info).color(p.hint).small());
        ui.add_space(6.0);

        ui.horizontal(|ui| {
            let resp = self.secondary_btn(ui, "智能勾选 (分析主脚本 import)");
            if resp.clicked() { self.need_smart_plugins = true; }
            resp.on_hover_text(
                "对主脚本做 AST 静态分析 (不执行代码), 识别 tkinter/PySide6/numpy 等依赖, 自动勾选对应插件。\n不影响您已手动勾选/取消的其他插件。",
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(RichText::new(format!("已选 {}", self.cfg.plugins.len()))
                    .color(p.hint).small());
            });
        });
        ui.add_space(10.0);

        let plugins = &mut self.cfg.plugins;
        for (group_title, items) in &groups {
            group_box(ui, p, group_title, |ui| {
                const COLS: usize = 5;
                egui::Grid::new(format!("grid_{group_title}"))
                    .num_columns(COLS)
                    .spacing([18.0, 8.0])
                    .show(ui, |ui| {
                        for (i, (name, tip)) in items.iter().enumerate() {
                            let checked = plugins.contains(name);
                            let mut c = checked;
                            let resp = ui.checkbox(&mut c, name.as_str());
                            if !tip.is_empty() {
                                resp.on_hover_text(tip.as_str());
                            }
                            if c != checked {
                                if c {
                                    plugins.push(name.clone());
                                } else {
                                    plugins.retain(|x| x != name);
                                }
                            }
                            if (i + 1) % COLS == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });
            ui.add_space(6.0);
        }
    }

    // ---- Tab 2: 数据与模块 ----

    fn render_data_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        // 数据资源仅单文件模式有效; 其他模式下停用填写并说明原因 (app.py _sync_data_tab_mode)
        let is_onefile = self.cfg.mode == "onefile";
        if !is_onefile {
            let mode_label = match self.cfg.mode.as_str() {
                "onedir" => "单目录打包",
                "module" => "打包为模块",
                _ => "单文件打包",
            };
            ui.label(
                RichText::new(format!(
                    "数据目录/文件仅在单文件打包 (--onefile) 模式下有效。当前模式「{mode_label}」已停用填写, \
                     切换到单文件模式后恢复; 已添加的条目会保留, 不会丢失。"
                ))
                .color(p.hint)
                .small(),
            );
            ui.add_space(6.0);
        }

        let mut add_dir = false;
        let mut add_file = false;
        {
            let Self { cfg, .. } = self;
            ui.add_enabled_ui(is_onefile, |ui| {
                group_box(ui, p, "数据目录", |ui| {
                    add_dir = render_path_list(ui, &mut cfg.data_dirs, "＋ 添加目录...");
                });
                group_box(ui, p, "数据文件", |ui| {
                    add_file = render_path_list(ui, &mut cfg.data_files, "＋ 添加文件...");
                });
            });
        }
        if add_dir {
            self.need_add_data_dir = true;
        }
        if add_file {
            self.need_add_data_file = true;
        }
        group_box(ui, p, "包含包 (include-packages)", |ui| {
            render_list_inner(ui, p, &mut self.cfg.include_packages);
        });
        group_box(ui, p, "包含模块 (include-modules)", |ui| {
            render_list_inner(ui, p, &mut self.cfg.include_modules);
        });
        group_box(ui, p, "排除模块 (nofollow-import-to)", |ui| {
            render_list_inner(ui, p, &mut self.cfg.exclude_modules);
        });
    }

    // ---- Tab 3: 元信息 ----

    fn render_meta_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        // Grid 内的输入框按「面板宽 - 标签列 - 列间距」算死, 避免无限宽把行撑出面板
        let input_w = (ui.available_width() - 92.0 - 14.0).max(160.0);
        egui::Grid::new("meta_grid")
            .num_columns(2)
            .min_col_width(92.0)
            .spacing([14.0, 10.0])
            .show(ui, |ui| {
                ui.label(RichText::new("公司名称:").color(p.label));
                ui.add_sized(
                    [input_w, 24.0],
                    egui::TextEdit::singleline(&mut self.cfg.company_name),
                );
                ui.end_row();
                ui.label(RichText::new("产品名称:").color(p.label));
                ui.add_sized(
                    [input_w, 24.0],
                    egui::TextEdit::singleline(&mut self.cfg.product_name),
                );
                ui.end_row();
                ui.label(RichText::new("文件版本:").color(p.label));
                ui.add_sized(
                    [input_w, 24.0],
                    egui::TextEdit::singleline(&mut self.cfg.file_version).hint_text("如 1.0.0"),
                );
                ui.end_row();
                ui.label(RichText::new("产品版本:").color(p.label));
                ui.add_sized(
                    [input_w, 24.0],
                    egui::TextEdit::singleline(&mut self.cfg.product_version).hint_text("如 1.0.0"),
                );
                ui.end_row();
                ui.label(RichText::new("文件描述:").color(p.label));
                ui.add_sized(
                    [input_w, 24.0],
                    egui::TextEdit::singleline(&mut self.cfg.file_description),
                );
                ui.end_row();
                ui.label(RichText::new("版权信息:").color(p.label));
                ui.add_sized(
                    [input_w, 24.0],
                    egui::TextEdit::singleline(&mut self.cfg.copyright),
                );
                ui.end_row();
            });
        ui.add_space(10.0);
        let hint = if cfg!(windows) {
            "提示: 这些信息会写入打包产物的 Windows 文件属性中。"
        } else {
            "提示: 这些元信息仅对 Windows 目标产物生效, 当前平台打包时会被忽略。"
        };
        ui.label(RichText::new(hint).color(p.hint).small());
    }

    // ---- Tab 4: 高级 ----

    fn render_advanced_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        ui.label(RichText::new("附加参数 (空格分隔, 需带 -- 前缀):").color(p.label));
        ui.add_space(8.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.cfg.extra_args).hint_text(
                "示例: --python-flag=no_site  --windows-uac-admin  --nofollow-import-to=tkinter",
            ),
        );
        ui.add_space(8.0);
        ui.label(
            RichText::new("提示: 在此填写任何 Nuitka 命令行参数, 会直接追加到最终命令。")
                .color(p.hint)
                .small(),
        );
    }

    // ---- Tab 5: 解释器 ----

    fn render_python_tab(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        // 首次进入后台扫描, 不阻塞界面
        if !self.python_scanned && self.python_rx.is_none() {
            self.start_python_scan();
        }

        group_box(ui, p, "Python 解释器", |ui| {
            let current = builder::resolve_python();
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("当前使用:").color(p.label));
                match &current {
                    Some(path) => {
                        let ver = self
                            .pythons
                            .iter()
                            .find(|i| {
                                i.path
                                    .to_string_lossy()
                                    .eq_ignore_ascii_case(&path.to_string_lossy())
                            })
                            .map(|i| format!("Python {}  ", i.version))
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!("{ver}{}", path.display()))
                                .color(p.text)
                                .monospace(),
                        );
                    }
                    None => {
                        ui.label(RichText::new("未找到 Python").color(p.status_fail));
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if self.secondary_btn(ui, "选择解释器").clicked() {
                    self.need_pick_python = true;
                }
                if self.secondary_btn(ui, "重新扫描").clicked() {
                    self.python_scanned = false;
                    self.start_python_scan();
                }
            });
            ui.add_space(4.0);
        });

        group_box(ui, p, "已找到的解释器", |ui| {
            if self.python_rx.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("正在扫描...").color(p.hint));
                });
                return;
            }
            let auto_sel = self.cfg.python.trim().is_empty();
            if ui.selectable_label(auto_sel, "Auto").clicked() {
                self.set_python_choice(String::new());
            }
            for info in self.pythons.clone() {
                let sel = !self.cfg.python.trim().is_empty()
                    && self
                        .cfg
                        .python
                        .trim()
                        .eq_ignore_ascii_case(&info.path.to_string_lossy());
                let text = format!(
                    "{}   {}   [{}]",
                    info.version,
                    info.path.display(),
                    info.source
                );
                if ui.selectable_label(sel, text).clicked() {
                    self.set_python_choice(info.path.to_string_lossy().to_string());
                }
            }
            if self.pythons.is_empty() && self.python_scanned {
                ui.label(RichText::new("无可用 Python 解释器").color(p.status_fail));
            }
        });
    }

    /// 切换解释器: 空字符串=自动; 否则为完整路径
    fn set_python_choice(&mut self, path: String) {
        let path = path.trim().to_string();
        self.cfg.python = path.clone();
        self.log_lines
            .push(("========== 解释器 ==========".into(), LogLevel::Cmd));
        if path.is_empty() {
            builder::set_python_override(None);
            let msg = if cfg!(windows) {
                "已切换为自动探测 (py.exe 优先)"
            } else {
                "已切换为自动探测 (python3 优先)"
            };
            self.log_lines.push((msg.into(), LogLevel::Ok));
        } else {
            builder::set_python_override(Some(std::path::PathBuf::from(&path)));
            self.log_lines
                .push((format!("已切换为: {path}"), LogLevel::Ok));
            self.log_lines.push((
                "建议重新执行环境检查, 确认该解释器已安装 Nuitka".into(),
                LogLevel::Warn,
            ));
        }
        // 插件列表依赖解释器里的 Nuitka, 作废后重新扫描
        self.plugin_groups = None;
        self.plugin_rx = None;
        self.python_scanned = false;
        self.need_save = true;
    }

    fn start_python_scan(&mut self) {
        if self.python_rx.is_some() {
            return;
        }
        let (tx, rx) = crossbeam_channel::unbounded::<Vec<deps::PythonInfo>>();
        self.python_rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(deps::find_pythons());
        });
    }

    /// 手动选择解释器 (允许任意目录下的 python.exe / 可执行文件)
    fn pick_python(&mut self) {
        let mut dlg = rfd::FileDialog::new().set_title("选择 Python 解释器");
        #[cfg(windows)]
        {
            dlg = dlg.add_filter("Python 解释器", &["exe"]);
        }
        if let Some(dir) = builder::resolve_python().as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }
        if let Some(path) = dlg.pick_file() {
            self.set_python_choice(path.to_string_lossy().to_string());
        }
    }

    // ============= 日志面板 =============
    // Python CollapsibleBox + QPlainTextEdit + log_btns
    // 滚动: QPlainTextEdit._log 每次 ensureCursorVisible (自动贴底)
    // 失败时: _jump_to_first_error 自动选中第一条 FATAL/ERROR 行

    fn render_log_panel(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        let arrow = if self.log_open { "▼" } else { "▶" };

        // 拖动条只改 self.log_height, 不参与内容测量, 不会自动抬高面板
        if self.log_open {
            let (grip_rect, grip) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 5.0), egui::Sense::drag());
            if grip.hovered() || grip.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
            if grip.dragged() {
                let max_h = (ui.ctx().content_rect().height() * 0.75).max(200.0);
                self.log_height = (self.log_height - grip.drag_delta().y).clamp(120.0, max_h);
            }
            let c = if grip.hovered() || grip.dragged() {
                p.focus_border
            } else {
                p.group_border
            };
            let cx = grip_rect.center().x;
            ui.painter().hline(
                cx - 22.0..=cx + 22.0,
                grip_rect.center().y,
                Stroke::new(2.0_f32, c),
            );
        }

        let mut toggle = false;
        ui.horizontal(|ui| {
            let resp = ui.add(
                egui::Label::new(
                    RichText::new(format!("{arrow} 构建日志"))
                        .strong()
                        .color(p.group_title),
                )
                .sense(egui::Sense::click()),
            );
            if resp.clicked() {
                toggle = true;
            }
        });
        if toggle {
            self.log_open = !self.log_open;
        }

        if !self.log_open {
            return;
        }

        egui::Frame::default()
            .fill(p.group_bg)
            .stroke(Stroke::new(1.0_f32, p.group_border))
            .corner_radius(CornerRadius::same(6u8))
            .inner_margin(Margin::symmetric(10i8, 7i8))
            .show(ui, |ui| {
                // 面板高度固定, 内部用 bottom_up: 按钮钉在底部, 日志框吃掉上方剩余空间。
                // 日志再多/滚动再远, 都只影响 ScrollArea 内部, 绝不会改变面板高度。
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.with_layout(egui::Layout::bottom_up(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        let env = self.secondary_btn_en(ui, "环境检查", !self.building);
                        #[cfg(windows)]
                        let mingw = self.secondary_btn_en(ui, "下载 MinGW64", !self.building);
                        // 环境检查发现 Nuitka 缺失/过旧时, 显示一键安装/升级按钮
                        let fix = if self.env_nuitka_fix.is_empty() {
                            None
                        } else {
                            let label = if self.env_nuitka_fix == "upgrade" {
                                "升级 Nuitka"
                            } else {
                                "安装 Nuitka"
                            };
                            Some(self.secondary_btn_en(ui, label, !self.building))
                        };
                        let preview = self.secondary_btn(ui, "预览命令");
                        let clear = self.secondary_btn(ui, "清空日志");

                        if env.clicked() { self.need_env_check = true; }
                        #[cfg(windows)]
                        if mingw.clicked() {
                            self.log_lines.push((
                                "MinGW64 自动下载暂未实现, 请从 https://winlibs.com 手动下载解压后把 bin 目录加入 PATH".into(),
                                LogLevel::Warn,
                            ));
                        }
                        if fix.is_some_and(|r| r.clicked()) { self.need_nuitka_fix = true; }
                        if preview.clicked() { self.preview_command(); }
                        if clear.clicked() {
                            self.log_lines.clear();
                            self.jump_to_error = None;
                            self.auto_scroll = true;
                        }

                        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} 行", self.log_lines.len()))
                                .color(p.hint).small());
                        });
                    });

                    ui.add_space(6.0);

                    // 日志框占满按钮行上方的全部空间
                    let inner_h = (ui.available_height() - 12.0).max(0.0);

                    // QPlainTextEdit 样式: 背景 #f7f9fc / #111214, 边框 #b8c6d9 / #3f4248
                    egui::Frame::default()
                        .fill(p.log_bg)
                        .stroke(Stroke::new(1.0_f32, p.log_border))
                        .corner_radius(CornerRadius::same(6u8))
                        .inner_margin(Margin::same(6i8))
                        .show(ui, |ui| {
                            // 强制 top_down, 避免继承 bottom_up 导致日志倒序
                            ui.with_layout(egui::Layout::top_down(Align::Min), |ui| {
                                ui.spacing_mut().item_spacing.y = 4.0;
                                ui.set_min_height(inner_h);
                                ui.set_max_height(inner_h);

                                let jump = self.jump_to_error;
                                let auto = self.auto_scroll;
                                let mut jumped = false;

                                ScrollArea::vertical()
                                    .id_salt("log_scroll")
                                    .auto_shrink([false, false])
                                    .stick_to_bottom(auto && jump.is_none())
                                    .show(ui, |ui| {
                                        if self.log_lines.is_empty() {
                                            ui.label(RichText::new("等待开始打包...").color(p.hint).monospace());
                                            return;
                                        }
                                        for (i, (line, level)) in self.log_lines.iter().enumerate() {
                                            let (color, bold) = match level {
                                                LogLevel::Error => (p.log_error, false),
                                                LogLevel::Warn => (p.log_warn, false),
                                                LogLevel::Ok => (p.log_ok, false),
                                                LogLevel::Cmd => (p.log_cmd, true),
                                                LogLevel::Line => (p.log_text, false),
                                            };
                                            let mut text = RichText::new(line.as_str()).monospace().color(color);
                                            if bold { text = text.strong(); }
                                            let resp = ui.label(text);
                                            if jump == Some(i) {
                                                resp.scroll_to_me(Some(Align::Center));
                                                jumped = true;
                                            }
                                        }
                                    });

                                if jumped { self.jump_to_error = None; }
                            });
                        });
                });
            });
    }

    // ============= 底部操作栏 =============
    // ThreeBodyIndicator + lbl_status(stretch) + [开始打包] [取消]

    fn render_bottom_bar(&mut self, ui: &mut egui::Ui) {
        let p = self.pal();
        ui.horizontal(|ui| {
            // 固定占位 36x36; 仅打包中绘制 (对应 paintEvent 里 if not self._running: return)
            let t = self.anim_start.elapsed().as_secs_f32();
            three_body_indicator(ui, t, self.building);
            let color = match self.status_level {
                StatusLevel::Success => p.status_success,
                StatusLevel::Error => p.status_fail,
                StatusLevel::Normal => p.status_text,
            };
            ui.label(RichText::new(self.status_text.as_str()).color(color));

            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let cancel = self.secondary_btn_en(ui, "取消", self.building);
                ui.add_space(8.0);
                let start = self.primary_btn_en(ui, "开始打包", !self.building);
                if start.clicked() {
                    self.need_start = true;
                }
                if cancel.clicked() {
                    self.need_cancel = true;
                }
            });
        });
    }

    // ============= 失败/成功弹窗 (QMessageBox 复刻) =============

    fn render_popup(&mut self, ctx: &egui::Context) {
        let Some((title, body)) = self.popup.clone() else {
            return;
        };
        let p = self.pal();
        let mut close = false;
        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ctx, |ui| {
                ui.set_max_width(560.0);
                ui.label(RichText::new(body).color(p.text));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if self.primary_btn(ui, "确定").clicked() {
                        close = true;
                    }
                });
            });
        if close {
            self.popup = None;
            if self.popup_confirm_close {
                // 打包中确认退出: 先杀掉 Nuitka/scons 进程树再关窗 (app.py closeEvent)
                self.popup_confirm_close = false;
                self.allow_close = true;
                crate::builder::stop_all_builds();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    // ============= 通用小部件 =============

    fn lbl(&self, ui: &mut egui::Ui, text: &str) {
        let p = self.pal();
        // 固定 92px 标签列, 右对齐并垂直居中 (Qt: AlignRight | AlignVCenter)
        let (rect, _) = ui.allocate_exact_size(egui::vec2(92.0, 24.0), egui::Sense::hover());
        let font = egui::TextStyle::Body.resolve(ui.style());
        ui.painter().text(
            rect.right_center(),
            egui::Align2::RIGHT_CENTER,
            text,
            font,
            p.label,
        );
    }

    /// 主按钮 (primaryBtn)
    fn primary_btn(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        self.primary_btn_en(ui, text, true)
    }

    fn primary_btn_en(&self, ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
        let p = self.pal();
        let (fill, fg) = if enabled {
            (p.primary, Color32::WHITE)
        } else {
            (p.primary_disabled_bg, p.primary_disabled_fg)
        };
        let btn = egui::Button::new(RichText::new(text).color(fg).strong())
            .corner_radius(CornerRadius::same(5u8))
            .min_size(egui::vec2(112.0, 34.0))
            .fill(fill)
            .stroke(Stroke::NONE);
        ui.add_enabled(enabled, btn)
    }

    /// 普通按钮 (QPushButton)
    fn secondary_btn(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        self.secondary_btn_en(ui, text, true)
    }

    fn secondary_btn_en(&self, ui: &mut egui::Ui, text: &str, enabled: bool) -> egui::Response {
        let p = self.pal();
        let (fill, border, fg) = if enabled {
            (p.btn_bg, p.input_border, p.label)
        } else {
            (p.btn_disabled_bg, p.btn_disabled_border, p.btn_disabled_fg)
        };
        let btn = egui::Button::new(RichText::new(text).color(fg))
            .corner_radius(CornerRadius::same(5u8))
            .min_size(egui::vec2(70.0, 28.0))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, border));
        ui.add_enabled(enabled, btn)
    }
}

// 列表编辑辅助（数据与模块页）
fn render_list_inner(ui: &mut egui::Ui, p: &Palette, list: &mut Vec<String>) {
    let mut to_remove: Vec<usize> = Vec::new();
    for (i, item) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 36.0).max(80.0);
            ui.add_sized([width, 22.0], egui::TextEdit::singleline(item));
            if ui.small_button("✖").clicked() {
                to_remove.push(i);
            }
        });
    }
    for i in to_remove.into_iter().rev() {
        list.remove(i);
    }
    ui.horizontal(|ui| {
        if ui.button("+ 添加").clicked() {
            list.push(String::new());
        }
    });
    let _ = p;
}

/// 数据目录/文件列表: 添加按钮不新增空行, 由调用方调起系统选择器回填
fn render_path_list(ui: &mut egui::Ui, list: &mut Vec<String>, add_label: &str) -> bool {
    let mut to_remove: Vec<usize> = Vec::new();
    for (i, item) in list.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 36.0).max(80.0);
            ui.add_sized([width, 22.0], egui::TextEdit::singleline(item));
            if ui.small_button("✖").clicked() {
                to_remove.push(i);
            }
        });
    }
    for i in to_remove.into_iter().rev() {
        list.remove(i);
    }
    ui.horizontal(|ui| ui.button(add_label).clicked()).inner
}

/// 大小写不敏感地去掉路径前缀, 返回相对部分
fn relative_path_ci(
    base: &std::path::Path,
    target: &std::path::Path,
) -> Option<std::path::PathBuf> {
    let b: Vec<_> = base.components().collect();
    let t: Vec<_> = target.components().collect();
    if b.is_empty() || t.len() < b.len() {
        return None;
    }
    for (x, y) in b.iter().zip(t.iter()) {
        if x.as_os_str().to_string_lossy().to_lowercase()
            != y.as_os_str().to_string_lossy().to_lowercase()
        {
            return None;
        }
    }
    let mut rel = std::path::PathBuf::new();
    for c in &t[b.len()..] {
        rel.push(c.as_os_str());
    }
    Some(rel)
}

impl eframe::App for NuitkaApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 打包中关闭窗口: 先弹确认, 取消关闭; 确认后杀进程树再退出
        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close {
            if self.building {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                if self.popup.is_none() {
                    self.popup = Some((
                        "确认".into(),
                        "打包正在进行, 确定退出吗? 将终止 Nuitka 进程。".into(),
                    ));
                    self.popup_confirm_close = true;
                }
            }
        }

        // 主题变化时重建 Visuals（浅色/暗色配置文件切换）
        if self.applied_theme != self.theme {
            theme::apply(ctx, self.pal());
            self.applied_theme = self.theme.clone();
        }

        // 成功状态 2 秒后恢复默认色 (QTimer.singleShot(2000))
        if self.status_level == StatusLevel::Success {
            if let Some(t) = self.status_timer {
                if t.elapsed() >= Duration::from_secs(2) {
                    self.status_level = StatusLevel::Normal;
                    self.status_timer = None;
                }
            }
        }

        self.poll_logs();
        self.render(ctx);

        // 仅在有动画或后台任务时定时重绘; 空闲时交给输入事件驱动, 避免空转
        let interval = if self.building {
            Some(16) // 三体动画 ~60FPS
        } else if self.rx.is_some()
            || self.aux_rx.is_some()
            || self.smart_rx.is_some()
            || self.plugin_rx.is_some()
            || self.python_rx.is_some()
            || self.status_timer.is_some()
        {
            Some(50) // 轮询后台结果
        } else {
            None
        };
        if let Some(ms) = interval {
            ctx.request_repaint_after(Duration::from_millis(ms));
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        crate::builder::stop_all_builds();
        let _ = config::save_config(&self.cfg);
    }
}
