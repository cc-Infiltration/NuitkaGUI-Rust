//! 构建日志分析 —— 移植自 NuitkaGUI/modules/app.py。
//!
//! - `FAILURE_RULES` / `analyze_failure`: 失败原因诊断 (对应 app.py 的 FAILURE_RULES)
//! - `extract_error_snippets`: 提取 File/行号相关错误片段
//! - `classify_line`: 行级分级 (FATAL/ERROR/WARNING 上色)
//! - `progress_for_line`: 阶段关键字 → 状态文字 + 百分比
//! - `first_error_index`: 第一条 FATAL/ERROR 行 (自动跳转用)

use std::collections::HashSet;

use regex::Regex;

// ============= 日志行级别 =============

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Normal,
    Warn,
    Error,
}

/// 行级别智能分级关键字 (app.py _LOG_LEVEL_HINTS)
const LOG_LEVEL_HINTS: &[(&str, LineKind)] = &[
    ("fatal", LineKind::Error),
    ("traceback", LineKind::Error),
    ("exception", LineKind::Error),
    ("error:", LineKind::Error),
    ("error c", LineKind::Error),   // MSVC C 编译器错误
    ("  error ", LineKind::Error),  // Nuitka 模块内的 ERROR 标记
    ("warning:", LineKind::Warn),
    ("warning c", LineKind::Warn),  // MSVC C 编译器警告 (如 C4819)
    ("  warning ", LineKind::Warn),
];

/// 按关键字判断日志行级别
pub fn classify_line(line: &str) -> LineKind {
    let low = line.to_lowercase();
    for &(hint, kind) in LOG_LEVEL_HINTS {
        if low.contains(hint) {
            return kind;
        }
    }
    LineKind::Normal
}

// ============= 构建阶段进度 (app.py PROGRESS_STEPS) =============

const PROGRESS_STEPS: &[(&str, &str, u32)] = &[
    ("starting python compilation", "启动 Nuitka", 2),
    ("downloading", "下载资源", 5),
    ("completed python level compilation", "Python 编译完成", 35),
    ("generating source code", "生成 C 代码", 50),
    ("running data composer", "生成数据", 60),
    ("running c compilation", "C 编译开始", 72),
    ("c linking", "链接obj", 90),
    ("successfully created", "完成", 100),
];

/// 命中阶段关键字时返回 (阶段名, 百分比), 取第一个命中
pub fn progress_for_line(line: &str) -> Option<(&'static str, u32)> {
    let low = line.to_lowercase();
    for &(kw, label, pct) in PROGRESS_STEPS {
        if low.contains(kw) {
            return Some((label, pct));
        }
    }
    None
}

// ============= 失败原因诊断 (app.py FAILURE_RULES) =============
// 规则匹配真实报错文案, 不用命令行参数名做关键词, 否则会误报。
// 命名组 (?P<path>...) 提取实际路径, 经 {path} 填入标题/建议。

pub struct FailureRule {
    pub pattern: &'static str,
    pub title: &'static str,
    pub fix: &'static str,
}

pub static FAILURE_RULES: &[FailureRule] = &[
    FailureRule {
        pattern: r#"icon path ['"](?P<path>[^'"]+)['"] does not exist"#,
        title: "图标文件路径不存在",
        fix: "请检查「Windows 信息」页签的图标设置: 当前路径 '{path}' 不存在, 请重新选择有效的 .ico 文件",
    },
    FailureRule {
        pattern: r#"(?:sconslockfailure: )?timeout waiting for lock on ['"](?P<path>[^'"]+)['"]|sconslockfailure"#,
        title: "Scons 编译锁超时 (缓存被占用)",
        fix: "通常是有另一个 Nuitka 打包进程在运行, 或杀毒软件锁定了 Nuitka 缓存。建议: ① 关闭其它打包窗口后重试; ② 仍失败则删除缓存目录 %LOCALAPPDATA%\\Nuitka 后重试; ③ 杀毒软件拦截请把 Nuitka 缓存目录加入白名单。 (锁文件: {path})",
    },
    FailureRule {
        pattern: r#"cannot use '--mingw64' on python|mingw64.{0,40}not supported|no suitable c compiler|did not find.{0,40}(c compiler|compiler)"#,
        title: "缺少可用的 C 编译器",
        fix: "Python 3.13+ 必须使用 MSVC: winget install Microsoft.VisualStudio.2022.BuildTools",
    },
    FailureRule {
        pattern: r#"unknown plug-?in"#,
        title: "插件名不正确",
        fix: "检查插件名拼写与大小写(如 pyside6/pyqt6 均为小写), 并确认已安装对应依赖",
    },
    FailureRule {
        pattern: r#"invalid version number"#,
        title: "Windows 版本号格式错误",
        fix: "版本号只能包含数字和点(如 1.0.0), 不要带 V/v 前缀",
    },
    FailureRule {
        pattern: r#"no module named|modulenotfounderror|importerror"#,
        title: "目标脚本缺少 Python 依赖",
        fix: "先安装日志中提到的模块: pip install <模块名>",
    },
    FailureRule {
        pattern: r#"cannot add data (file|dir)|include-data-.*not exist|source.*does not exist"#,
        title: "数据文件/目录路径错误",
        fix: "检查「数据与模块」中填写的本地路径是否存在",
    },
    FailureRule {
        pattern: r#"no space left on device|磁盘空间不足|insufficient disk space"#,
        title: "磁盘空间不足",
        fix: "清理磁盘空间, 或把输出目录改到空间充足的磁盘",
    },
    FailureRule {
        pattern: r#"permission denied|access is denied|拒绝访问"#,
        title: "没有写入权限",
        fix: "以管理员身份运行程序, 或把输出目录改到可写位置",
    },
    FailureRule {
        pattern: r#"error c2001|warning c4819|code page \(936\)|代码页\(?936"#,
        title: "工程路径含中文导致 MSVC 编码错误 (C4819/C2001)",
        fix: "MSVC 在代码页 936 下无法解析生成的 C 头文件中的中文。请把工程与输出目录移到纯英文路径(如 D:\\Code\\Python\\Tool\\NuitkaGUI)后重试; 也可在 Visual Studio 安装器中勾选 English language pack。",
    },
    FailureRule {
        pattern: r#"fatal error c\d{4}|error c\d{3,4}|\.c\(.+\)\s*:\s*error"#,
        title: "C 编译器报错 (目标代码或第三方扩展)",
        fix: "查看日志中具体 C 错误行; 多为第三方库需更新、或缺少 C 头文件",
    },
    FailureRule {
        pattern: r#"failed unexpectedly in scons|scons.*backend"#,
        title: "C 编译阶段异常退出 (Scons)",
        fix: "多为编译器或缓存问题: 清理 Nuitka 缓存后重试, 必要时重装 MSVC Build Tools",
    },
    FailureRule {
        pattern: r#"unknown option|no such option|not recognized option|option[^\n]{0,25}unknown"#,
        title: "参数不被当前 Nuitka 支持",
        fix: "升级 Nuitka: pip install -U nuitka",
    },
    FailureRule {
        pattern: r#"failed to download '(?P<path>[^']+)'"#,
        title: "Nuitka 依赖下载失败",
        fix: "无法下载 '{path}'。请检查网络/代理(或关闭代理)后重试; 也可按日志中给出的缓存路径手动下载放入, 再重新打包。",
    },
    FailureRule {
        pattern: r#"download.{0,20}failed|timed out|无法连接|网络错误"#,
        title: "网络/下载失败",
        fix: "检查网络后重试; 使用代理时请先配置系统代理",
    },
    FailureRule {
        pattern: r#"system cannot find|系统找不到指定的文件|winerror 2"#,
        title: "找不到命令或文件",
        fix: "脚本/输出路径不存在; 打包需要本机已安装 Python 且包含 Nuitka",
    },
    FailureRule {
        pattern: r#"syntaxerror|indentationerror"#,
        title: "目标脚本存在语法错误",
        fix: "先在 IDE 中运行目标脚本, 确认无语法错误再打包",
    },
    FailureRule {
        pattern: r#"failed to create|cannot create output|could not create"#,
        title: "无法创建输出目录/文件",
        fix: "检查输出目录路径是否合法、权限是否足够",
    },
];

/// 识别失败原因, 返回去重保序的 (标题, 建议); 无命中返回空, 兜底提示由 UI 层给出。
pub fn analyze_failure(log_text: &str) -> Vec<(String, String)> {
    let low = log_text.to_lowercase();
    let mut found: Vec<(String, String)> = Vec::new();

    for rule in FAILURE_RULES {
        let Ok(re) = Regex::new(rule.pattern) else { continue };
        let Some(caps) = re.captures(&low) else { continue };

        let mut title = rule.title.to_string();
        let mut fix = rule.fix.to_string();
        match caps.name("path") {
            Some(p) => {
                let path = p.as_str();
                title = title.replace("{path}", path);
                fix = fix.replace("{path}", path);
            }
            None => {
                fix = fix.replace(" (锁文件: {path})", "").replace("{path}", "");
            }
        }
        found.push((title, fix));
    }

    // 按标题去重（保序）
    let mut seen: HashSet<String> = HashSet::new();
    found.retain(|(t, _)| seen.insert(t.clone()));
    found
}

// ============= 错误片段提取 (app.py extract_error_snippets) =============

/// File/行号相关错误行正则：Python traceback / MSVC C 错误 / Nuitka FATAL 路径
const FILE_LINE_PATTERNS: &[&str] = &[
    // Python traceback: File "xxx.py", line 42
    r#"(?m)^\s*File\s+["']([^"']+)["'].*$"#,
    // MSVC C 错误: xxx.c(123) : error Cxxxx
    r#"(?m)^(.+\.[A-Za-z0-9]+)\((\d+)\)\s*:\s*error.*$"#,
    // Nuitka FATAL/ERROR 中含具体文件路径
    r#"(?i)(fatal|error)[^\n]*['"]?([A-Za-z]:[\\/][^'"\n]+|[/][^'"\n]+)['"]?"#,
];

/// 单行长度上限, 超过截断 (防日志注入/爆屏)
const MAX_SNIPPET_LEN: usize = 300;
/// 最多展示的错误片段数
const MAX_SNIPPETS: usize = 8;

/// 错误片段消毒: 去掉 \t \n \r 外的控制字符, 超长截断并 strip
fn sanitize_snippet(text: &str) -> String {
    let cleaned: String = text
        .trim()
        .chars()
        .filter(|c| !(c.is_control() && *c != '\t' && *c != '\n' && *c != '\r'))
        .collect();
    if cleaned.chars().count() > MAX_SNIPPET_LEN {
        let mut truncated: String = cleaned.chars().take(MAX_SNIPPET_LEN).collect();
        truncated.push_str("...");
        truncated
    } else {
        cleaned
    }
}

/// 从构建日志中提取与文件路径相关的实际错误行，去重保序、最多 8 条
pub fn extract_error_snippets(log_text: &str) -> Vec<String> {
    if log_text.is_empty() {
        return Vec::new();
    }
    let mut snippets: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for pat in FILE_LINE_PATTERNS {
        let Ok(re) = Regex::new(pat) else { continue };
        for m in re.find_iter(log_text) {
            let clean = sanitize_snippet(m.as_str());
            if clean.is_empty() || !seen.insert(clean.clone()) {
                continue;
            }
            snippets.push(clean);
            if snippets.len() >= MAX_SNIPPETS {
                return snippets;
            }
        }
    }
    snippets
}

// ============= 退出码说明 =============

/// 常见退出码说明 (失败时展示给用户)
pub fn exit_code_hint(code: i32) -> &'static str {
    match code {
        0 => "成功",
        1 => "Nuitka 通用错误, 需查看上方报错行",
        2 => "命令行用法错误, 或构建被中断",
        120 => "Nuitka 在启动/准备阶段异常退出 (常见: 依赖下载失败、网络代理、杀毒拦截、缓存目录无写权限)",
        103 => "py 启动器找不到匹配的 Python 版本",
        9009 => "找不到命令 (PATH 未配置)",
        _ => match code as u32 {
            0xC0000135 => "缺少 DLL (0xC0000135), 多为未安装 MSVC 运行库/编译器",
            0xC0000005 => "访问冲突 (0xC0000005), 多为 C 编译/链接阶段崩溃",
            0xC00000FD => "栈溢出 (0xC00000FD)",
            0xC0000409 => "进程异常终止 (0xC0000409), 常见于杀毒软件拦截或内存不足",
            _ => "Nuitka 非正常退出",
        },
    }
}

// ============= 定位第一条错误行 (app.py _jump_to_first_error) =============

const ERROR_KEYWORDS: &[&str] = &["fatal", "traceback", "error:", "  error ", "exception"];

/// 第一条 FATAL/ERROR 行的下标 (自动跳转用)
pub fn first_error_index(lines: &[String]) -> Option<usize> {
    for (i, line) in lines.iter().enumerate() {
        let low = line.to_lowercase();
        if ERROR_KEYWORDS.iter().any(|k| low.contains(*k)) {
            return Some(i);
        }
    }
    None
}
