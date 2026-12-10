#![allow(dead_code)]
//! Nuitka 构建命令的构造与执行。
//!
//! - `build_command`: 由配置生成命令行
//! - `run_build`: 后台线程执行打包并逐行输出日志

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use crossbeam_channel::{unbounded, Sender};
use regex::Regex;

// ---- 全局状态 ----

/// 活跃子进程 pid 列表
static ACTIVE_PIDS: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// 用户在本工具里手选的解释器 (完整路径); None = 自动探测
static PYTHON_OVERRIDE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// 设置手选解释器; 传 None 恢复自动探测
pub fn set_python_override(path: Option<PathBuf>) {
    *PYTHON_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = path;
}

fn python_override() -> Option<PathBuf> {
    PYTHON_OVERRIDE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

/// 取活跃进程表; 持锁期间只有 push/retain/drain, 一旦中毒直接沿用内部数据
fn active_pids() -> std::sync::MutexGuard<'static, Vec<u32>> {
    ACTIVE_PIDS.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- 日志消息类型 ----

#[derive(Debug, Clone)]
pub enum LogMsg {
    Cmd(String),
    Line(String),
    Warn(String),
    Ok(String),
    Error(String),
    Done(i32),
    MinGWDone(i32),
    /// 环境检查结果里的 Nuitka 状态: 0=正常 1=未安装 2=版本过旧
    NuitkaState(u8),
    /// Nuitka 一键安装/升级结束
    NuitkaFixDone(i32),
    /// 辅助任务 (环境检查等) 结束, 不改变构建状态
    AuxDone,
}

// ---- Python 解释器探测 ----

/// 解释器能否正常执行一条简单脚本 (排除 Windows 商店占位程序)
fn probe_python(python: &std::path::Path) -> bool {
    let mut c = Command::new(python);
    c.args(["-c", "print(1)"]).stdin(Stdio::null());
    no_window(&mut c);
    matches!(c.output(), Ok(o) if o.status.success())
}

/// py.exe 只是启动器, 换成它实际拉起的 python.exe 完整路径
fn real_python(path: PathBuf) -> PathBuf {
    if !path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("py.exe"))
    {
        return path;
    }
    let mut c = Command::new(&path);
    c.args(["-c", "import sys;print(sys.executable)"])
        .stdin(Stdio::null());
    no_window(&mut c);
    match c.output() {
        Ok(o) if o.status.success() => {
            let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if p.is_empty() {
                path
            } else {
                PathBuf::from(p)
            }
        }
        _ => path,
    }
}

fn probe_zstandard(python: &std::path::Path) -> bool {
    let mut c = Command::new(python);
    c.args([
        "-c",
        "import importlib.metadata as m;print(m.version('zstandard'))",
    ])
    .stdin(Stdio::null());
    no_window(&mut c);
    match c.output() {
        Ok(o) => o.status.success() && !String::from_utf8_lossy(&o.stdout).trim().is_empty(),
        Err(_) => false,
    }
}

/// 判断路径是否为可执行文件 (Windows 只看文件存在, Unix 还要求可执行位)
fn is_executable(p: &std::path::Path) -> bool {
    if !p.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 在 PATH 中查找可执行文件 (Windows 试 .exe, Unix 不拼扩展名)
fn which(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) { &["", ".exe"] } else { &[""] };
    for dir in std::env::split_paths(&path_var) {
        for ext in exts {
            let p = dir.join(format!("{name}{ext}"));
            if is_executable(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn python_candidates() -> Vec<PathBuf> {
    let mut cands: Vec<PathBuf> = Vec::new();
    // Windows 优先 py.exe: 它是系统登记的默认解释器 (通常是最新的 3.x),
    // 避免 PATH 里残留的旧 python.exe 抢先生效
    let names: &[&str] = if cfg!(windows) {
        &["py", "python", "python3"]
    } else {
        &["python3", "python"]
    };
    for name in names {
        if let Some(p) = which(name) {
            if !cands.contains(&p) {
                cands.push(p);
            }
        }
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let base = PathBuf::from(&local).join("Programs").join("Python");
            if let Ok(entries) = std::fs::read_dir(&base) {
                let mut dirs: Vec<_> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
                dirs.sort();
                dirs.reverse();
                for d in dirs {
                    let exe = d.join("python.exe");
                    if exe.exists() && !cands.contains(&exe) {
                        cands.push(exe);
                    }
                }
            }
        }
    }
    cands
}

/// 返回可运行 `python -m nuitka` 的真实解释器路径
pub fn resolve_python() -> Option<PathBuf> {
    // 手选优先: 直接用完整路径, 不管它装在什么位置
    if let Some(p) = python_override() {
        return Some(p);
    }
    static CACHE: OnceLock<Option<PathBuf>> = OnceLock::new();
    if let Some(c) = CACHE.get() {
        return c.clone();
    }
    let cands: Vec<PathBuf> = python_candidates().into_iter().map(real_python).collect();
    // 按优先级取第一个能正常执行的解释器, 而不是"碰巧装了 Nuitka 的那个",
    // 否则环境检查和实际构建可能落在两套不同的 Python 上
    let found = cands
        .iter()
        .find(|p| probe_python(p))
        .cloned()
        .or_else(|| cands.into_iter().next());
    let _ = CACHE.set(found.clone());
    found
}

/// 从文本中提取第一个 x.y.z 版本号
pub fn parse_version(text: &str) -> Option<String> {
    let re = Regex::new(r"[vV]?\s*(\d+(?:\.\d+)*)").unwrap();
    for line in text.lines() {
        if let Some(c) = re.captures(line.trim()) {
            return c.get(1).map(|m| m.as_str().to_string());
        }
    }
    None
}

// ---- extra_args 黑名单过滤 ----

static EXTRA_ARGS_BLOCKLIST: &[&str] = &[
    "--standalone",
    "--onefile",
    "--module",
    "--output-dir",
    "--output-filename",
    "--enable-console",
    "--windows-console-mode",
    "--windows-icon-from-ico",
    "--enable-plugin",
    "--disable-plugin",
    "--lto",
    "--jobs",
    "--assume-yes-for-downloads",
    "--remove-output",
    "--include-data-dir",
    "--include-data-files",
    "--include-package",
    "--include-module",
    "--nofollow-import-to",
    "--company-name",
    "--product-name",
    "--file-version",
    "--product-version",
    "--file-description",
    "--copyright",
];

/// 按空白与双引号拆分命令行参数
pub fn split_extra(text: &str) -> Vec<String> {
    let t = text.trim();
    if t.is_empty() {
        return Vec::new();
    }
    let mut result = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    for c in t.chars() {
        match c {
            '"' => in_quote = !in_quote,
            ' ' if !in_quote => {
                if !cur.is_empty() {
                    result.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(c),
        }
    }
    if !cur.is_empty() {
        result.push(cur);
    }
    result
}

/// 从 extra_args 剔除 UI 已管控的 flag
pub fn filter_extra_args(args: &[String]) -> (Vec<String>, Vec<String>) {
    let mut filtered = Vec::new();
    let mut blocked = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        if arg.starts_with("--") {
            let flag_name = arg.split('=').next().unwrap_or(arg);
            if EXTRA_ARGS_BLOCKLIST.contains(&flag_name) {
                blocked.push(flag_name.to_string());
                if !arg.contains('=') && i + 1 < args.len() && !args[i + 1].starts_with("--") {
                    i += 2;
                    continue;
                }
                i += 1;
                continue;
            }
        }
        filtered.push(arg.clone());
        i += 1;
    }
    (filtered, blocked)
}

// ---- 附加参数重复检测 (拼接命令前调用) ----

/// 可重复 flag: Nuitka 允许多次出现且均生效, 不参与重复告警
static REPEATABLE_EXTRA_FLAGS: &[&str] = &[
    "--enable-plugin",
    "--disable-plugin",
    "--include-package",
    "--include-module",
    "--include-data-dir",
    "--include-data-files",
    "--nofollow-import-to",
    "--plugin-parameter",
];

/// 附加参数中的一处重复
#[derive(Debug, Clone)]
pub struct ExtraArgIssue {
    /// flag 名, 如 --lto
    pub flag: String,
    /// 出现次数
    pub count: usize,
    /// 各次出现的原始形态, 如 ["--lto=yes", "--lto no"]
    pub forms: Vec<String>,
}

/// 分析附加参数的重复 flag, 兼容 `--flag=v` 与 `--flag v`。
/// 跳过可重复 flag; 结果按首次出现排序, 无重复时为空。
pub fn analyze_duplicate_extra_args(extra_text: &str) -> Vec<ExtraArgIssue> {
    let args = split_extra(extra_text);
    if args.is_empty() {
        return Vec::new();
    }

    // (flag, 原始形态)
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if !a.starts_with("--") {
            i += 1;
            continue;
        }
        let flag = a.split('=').next().unwrap_or(a).to_string();
        let mut form = a.clone();
        if !a.contains('=') && i + 1 < args.len() && !args[i + 1].starts_with('-') {
            form = format!("{} {}", a, args[i + 1]);
            i += 2;
        } else {
            i += 1;
        }
        entries.push((flag, form));
    }

    // 统计 (保序)
    let mut order: Vec<String> = Vec::new();
    let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut forms: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    for (flag, form) in entries {
        if !counts.contains_key(&flag) {
            order.push(flag.clone());
        }
        *counts.entry(flag.clone()).or_insert(0) += 1;
        let list = forms.entry(flag.clone()).or_default();
        if !list.contains(&form) {
            list.push(form);
        }
    }

    let mut issues = Vec::new();
    for flag in order {
        let count = counts.get(&flag).copied().unwrap_or(0);
        if count <= 1 {
            continue;
        }
        if REPEATABLE_EXTRA_FLAGS.contains(&flag.as_str()) {
            continue;
        }
        issues.push(ExtraArgIssue {
            flag: flag.clone(),
            count,
            forms: forms.remove(&flag).unwrap_or_default(),
        });
    }
    issues
}

// ---- 命令构造 ----

#[derive(Debug, Clone, Default)]
pub struct BuildConfig {
    pub script: String,
    pub output_dir: String,
    pub output_filename: String,
    pub mode: String,
    pub console: bool,
    pub icon: String,
    pub plugins: Vec<String>,
    pub lto: String,
    pub jobs: u32,
    pub remove_output: bool,
    pub data_dirs: Vec<String>,
    pub data_files: Vec<String>,
    pub include_packages: Vec<String>,
    pub include_modules: Vec<String>,
    pub exclude_modules: Vec<String>,
    pub company_name: String,
    pub product_name: String,
    pub file_version: String,
    pub product_version: String,
    pub file_description: String,
    pub copyright: String,
    pub extra_args: String,
}

#[cfg(windows)]
use crate::config::sanitize_version;

pub fn build_command(cfg: &BuildConfig) -> (Vec<String>, Vec<String>) {
    let python = match resolve_python() {
        Some(p) => p,
        None => return (Vec::new(), Vec::new()),
    };
    let mut cmd: Vec<String> = vec![
        python.to_string_lossy().into_owned(),
        "-m".into(),
        "nuitka".into(),
    ];

    match cfg.mode.as_str() {
        "module" => cmd.push("--module".into()),
        _ => {
            cmd.push("--standalone".into());
            if cfg.mode == "onefile" {
                cmd.push("--onefile".into());
            }
        }
    }
    if !cfg.output_dir.is_empty() {
        cmd.push(format!("--output-dir={}", cfg.output_dir));
    }
    if !cfg.output_filename.is_empty() {
        cmd.push(format!("--output-filename={}", cfg.output_filename));
    }

    #[cfg(windows)]
    {
        let mode = if cfg.console { "force" } else { "disable" };
        cmd.push(format!("--windows-console-mode={mode}"));
    }

    if !cfg.icon.is_empty() {
        #[cfg(windows)]
        {
            cmd.push(format!("--windows-icon-from-ico={}", cfg.icon));
            let icon_name = std::path::Path::new(&cfg.icon)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("a.ico");
            cmd.push(format!("--include-data-files={}={}", cfg.icon, icon_name));
        }
        // Linux 下 Nuitka 只支持把图标嵌入可执行文件, 作为桌面图标使用
        #[cfg(not(windows))]
        cmd.push(format!("--linux-icon={}", cfg.icon));
    }

    for p in &cfg.plugins {
        cmd.push(format!("--enable-plugin={p}"));
    }
    if cfg.lto == "yes" || cfg.lto == "no" {
        cmd.push(format!("--lto={}", cfg.lto));
    }
    if cfg.jobs > 1 {
        cmd.push(format!("--jobs={}", cfg.jobs));
    }
    cmd.push("--assume-yes-for-downloads".into());
    if cfg.remove_output {
        cmd.push("--remove-output".into());
    }
    for d in &cfg.data_dirs {
        cmd.push(format!("--include-data-dir={d}"));
    }
    for f in &cfg.data_files {
        cmd.push(format!("--include-data-files={f}"));
    }
    for p in &cfg.include_packages {
        cmd.push(format!("--include-package={p}"));
    }
    for m in &cfg.include_modules {
        cmd.push(format!("--include-module={m}"));
    }
    for m in &cfg.exclude_modules {
        cmd.push(format!("--nofollow-import-to={m}"));
    }

    #[cfg(windows)]
    {
        let meta: &[(&str, &str, &str)] = &[
            (&cfg.company_name, "company_name", "--company-name"),
            (&cfg.product_name, "product_name", "--product-name"),
            (&cfg.file_version, "file_version", "--file-version"),
            (&cfg.product_version, "product_version", "--product-version"),
            (
                &cfg.file_description,
                "file_description",
                "--file-description",
            ),
            (&cfg.copyright, "copyright", "--copyright"),
        ];
        for (val, key, flag) in meta {
            let v = val.trim();
            if v.is_empty() {
                continue;
            }
            let v = if *key == "file_version" || *key == "product_version" {
                sanitize_version(v)
            } else {
                v.to_string()
            };
            if !v.is_empty() {
                cmd.push(format!("{flag}={v}"));
            }
        }
    }

    let raw = split_extra(&cfg.extra_args);
    let (filtered, blocked) = filter_extra_args(&raw);
    cmd.extend(filtered);

    let script = cfg.script.trim();
    if !script.is_empty() {
        cmd.push(script.to_string());
    }
    (cmd, blocked)
}

pub fn mask_path_arg(arg: &str) -> String {
    if arg.is_empty() {
        return arg.to_string();
    }
    if let Some(idx) = arg.find('=') {
        let (flag, val) = arg.split_at(idx);
        let val = &val[1..];
        if val.contains('/') || val.contains('\\') {
            let p = std::path::Path::new(val.trim_end_matches(|c| c == '/' || c == '\\'));
            let bn = p.file_name().and_then(|n| n.to_str()).unwrap_or(val);
            return format!("{flag}={bn}");
        }
        return arg.to_string();
    }
    if arg.contains('/') || arg.contains('\\') {
        let p = std::path::Path::new(arg);
        return p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(arg)
            .to_string();
    }
    arg.to_string()
}

// ---- 进程执行 ----

/// 清洗子进程输出:
/// - 剥离行尾 \r\n (Windows 常见, 必须先处理)
/// - `\r` 刷新的进度条只保留最后一段
/// - 去掉 Nuitka 的 ANSI 转义 (ESC[...m)
fn clean_output_line(raw: &str) -> String {
    let stripped = raw.trim_end_matches(['\r', '\n']);
    if stripped.is_empty() {
        return String::new();
    }
    let last = stripped.rsplit('\r').next().unwrap_or(stripped);

    let mut out = String::with_capacity(last.len());
    let mut chars = last.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // 跳过 ESC [ ... 终止字节(@~)
            if chars.peek() == Some(&'[') {
                chars.next();
                while let Some(&n) = chars.peek() {
                    chars.next();
                    if ('@'..='~').contains(&n) {
                        break;
                    }
                }
            }
        } else if c != '\x07' {
            out.push(c);
        }
    }
    out.trim_end().to_string()
}

/// 子进程退出后取完读线程剩余输出, 否则最后一批报错行会随通道丢弃。
fn drain_remaining(
    tx: &Sender<LogMsg>,
    read_rx: &crossbeam_channel::Receiver<String>,
    idle: Duration,
) {
    loop {
        match read_rx.recv_timeout(idle) {
            Ok(l) => {
                let l = clean_output_line(&l);
                if !l.trim().is_empty() {
                    let _ = tx.send(LogMsg::Line(l));
                }
            }
            Err(_) => break, // Timeout 或 Disconnected
        }
    }
}

/// 按字节块读取子进程输出, 把 `\r` / `\n` / `\r\n` 都当作行分隔符
/// (等价 Python 的 universal newlines)。
///
/// Nuitka / pip 下载资源时用 `\r` 刷新同一行进度条且不带 `\n`, 若只按 `\n`
/// 切分 (`BufReader::read_until`) 会一直阻塞到缓冲区满才吐出一大段, 表现为
/// "日志卡死"; 一旦吐出又可能因缓冲边界截断使进度显示错乱 (如 `%5`)。
fn pump_lines(pipe: impl std::io::Read, tx: Sender<String>) {
    use std::io::{BufReader, Read};
    let mut r = BufReader::new(pipe);
    let mut pending: Vec<u8> = Vec::with_capacity(8192);
    let mut chunk = [0u8; 4096];
    loop {
        match r.read(&mut chunk) {
            Ok(0) => break, // EOF
            Ok(n) => {
                pending.extend_from_slice(&chunk[..n]);
                let mut start = 0usize;
                let mut i = 0usize;
                while i < pending.len() {
                    let b = pending[i];
                    if b == b'\r' || b == b'\n' {
                        let line = &pending[start..i];
                        if !line.is_empty() {
                            let _ = tx.send(String::from_utf8_lossy(line).into_owned());
                        }
                        // 吞掉 \r\n 的第二个字节, 避免在两行之间插入空行
                        if b == b'\r' && i + 1 < pending.len() && pending[i + 1] == b'\n' {
                            i += 2;
                        } else {
                            i += 1;
                        }
                        start = i;
                    } else {
                        i += 1;
                    }
                }
                if start > 0 {
                    pending.drain(..start);
                }
            }
            Err(_) => break,
        }
    }
    // flush 末尾未换行的残余
    if !pending.is_empty() {
        let _ = tx.send(String::from_utf8_lossy(&pending).into_owned());
    }
}

#[cfg(windows)]
fn kill_process_tree(pid: u32) {
    let windir = std::env::var("windir").unwrap_or_else(|_| r"C:\Windows".into());
    let taskkill = std::path::Path::new(&windir)
        .join("System32")
        .join("taskkill.exe");
    let mut c = Command::new(&taskkill);
    c.args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null());
    no_window(&mut c);
    let _ = c.output();
}

/// Unix: 子进程以自身 pid 为进程组号启动, 负号表示给整个进程组发信号
#[cfg(not(windows))]
fn kill_process_tree(pid: u32) {
    for sig in ["-TERM", "-KILL"] {
        let _ = Command::new("kill")
            .arg(sig)
            .arg("--")
            .arg(format!("-{pid}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        thread::sleep(Duration::from_millis(200));
    }
}

pub fn run_process(
    cmd: &[String],
    cwd: Option<&std::path::Path>,
    tx: &Sender<LogMsg>,
    stop: Arc<AtomicBool>,
    report_done: bool,
    // 额外环境变量 (对照 Python builder._build_env: CL=/utf-8、NUITKA_CACHE_DIR、QT_PLUGIN_PATH)
    envs: &[(String, String)],
) -> i32 {
    let (read_tx, read_rx) = unbounded::<String>();

    let mut command = Command::new(&cmd[0]);
    if cmd.len() > 1 {
        command.args(&cmd[1..]);
    }
    if let Some(c) = cwd {
        command.current_dir(c);
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    // 只统一 stdout/stderr 编码; 不要开 PYTHONUTF8, 否则 scons 会用 UTF-8
    // 解码 cl.exe 的代码页 936 输出, 中文变成 \xb9\xa4 这类乱码。
    command.env("PYTHONIOENCODING", "utf-8");
    for (k, v) in envs {
        command.env(k, v);
    }

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x00000200;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    // Unix: 自成进程组, 取消时能把 Nuitka / scons 子孙进程一起结束
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }

    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tx.send(LogMsg::Error(format!("无法启动命令: {e}")));
            if report_done {
                let _ = tx.send(LogMsg::Done(-1));
            }
            return -1;
        }
    };

    let pid = child.id();
    {
        let mut pids = active_pids();
        pids.push(pid);
    }

    // stdout/stderr 按 \r / \n 分割成行 (等价 Python universal newlines),
    // 下载进度条用 \r 刷新不带 \n 时也能及时读出, 避免日志卡死。
    if let Some(pipe) = child.stdout.take() {
        let tx = read_tx.clone();
        thread::spawn(move || pump_lines(pipe, tx));
    }
    if let Some(pipe) = child.stderr.take() {
        let tx = read_tx;
        thread::spawn(move || pump_lines(pipe, tx));
    }

    let exit_code: i32;
    loop {
        if stop.load(Ordering::Relaxed) {
            kill_process_tree(pid);
            let _ = child.wait();
            // 先取完剩余输出再通知界面, 避免丢最后几行
            drain_remaining(tx, &read_rx, Duration::from_millis(200));
            if report_done {
                let _ = tx.send(LogMsg::Done(-2));
            }
            exit_code = -2;
            break;
        }
        if let Ok(Some(status)) = child.try_wait() {
            let code = status.code().unwrap_or(-1);
            // 进程刚退出时读线程可能仍有缓冲行, 取完再发 Done
            drain_remaining(tx, &read_rx, Duration::from_millis(300));
            if report_done {
                let _ = tx.send(LogMsg::Done(code));
            }
            exit_code = code;
            break;
        }
        while let Ok(l) = read_rx.try_recv() {
            let l = clean_output_line(&l);
            if !l.trim().is_empty() {
                let _ = tx.send(LogMsg::Line(l));
            }
        }
        thread::sleep(Duration::from_millis(100));
    }

    {
        let mut pids = active_pids();
        pids.retain(|p| *p != pid);
    }

    exit_code
}

pub fn stop_all_builds() {
    let mut pids = active_pids();
    for pid in pids.drain(..) {
        kill_process_tree(pid);
    }
}

/// Debian/Ubuntu 的 Python 受 PEP 668 (externally-managed) 保护, 系统级 pip
/// 安装会被拒绝。检测到 EXTERNALLY-MANAGED 标记时补上 --break-system-packages。
pub fn pip_extra_flags(python: &std::path::Path) -> Vec<String> {
    if cfg!(windows) {
        return Vec::new();
    }
    let mut c = Command::new(python);
    c.args(["-c", "import sysconfig;print(sysconfig.get_path('stdlib'))"])
        .stdin(Stdio::null());
    no_window(&mut c);
    let Ok(o) = c.output() else { return Vec::new() };
    if !o.status.success() { return Vec::new(); }
    let stdlib = String::from_utf8_lossy(&o.stdout).trim().to_string();
    if stdlib.is_empty() { return Vec::new(); }
    if std::path::Path::new(&stdlib).join("EXTERNALLY-MANAGED").exists() {
        vec!["--break-system-packages".into()]
    } else {
        Vec::new()
    }
}

pub fn ensure_onefile_compression(
    python: &std::path::Path,
    tx: &Sender<LogMsg>,
    stop: Arc<AtomicBool>,
) -> bool {
    if probe_zstandard(python) {
        return true;
    }
    let _ = tx.send(LogMsg::Warn(
        "[环境] 缺少 onefile 压缩依赖 zstandard, 正在自动安装...".into(),
    ));
    let mut cmd = vec![
        python.to_string_lossy().into_owned(),
        "-m".into(),
        "pip".into(),
        "install".into(),
    ];
    let pep = pip_extra_flags(python);
    if !pep.is_empty() {
        let _ = tx.send(LogMsg::Warn(
            "[环境] 系统 Python 受 PEP 668 管理, 使用 --break-system-packages 安装".into(),
        ));
    }
    cmd.extend(pep);
    cmd.push("zstandard".into());
    let code = run_process(&cmd, None, tx, stop.clone(), false, &[]);
    if stop.load(Ordering::Relaxed) {
        let _ = tx.send(LogMsg::Error("[已取消] 停止安装 zstandard".into()));
        return false;
    }
    if code == 0 && probe_zstandard(python) {
        let _ = tx.send(LogMsg::Ok("[环境] zstandard 安装完成".into()));
    } else {
        let _ = tx.send(LogMsg::Warn(
            "[环境] zstandard 安装失败, 本次生成未压缩产物".into(),
        ));
    }
    true
}

// ---- 子进程环境 (对照 Python builder._build_env) ----

/// 探测 PySide/PyQt 的 Qt 插件目录 (同 Python 版 _detect_qt_plugin_dirs)
const QT_PLUGIN_PROBE: &str = r#"import os, importlib.util as u
dirs=[]
for b in ['PyQt5','PyQt6','PySide2','PySide6']:
    if not u.find_spec(b): continue
    try:
        m=__import__(b); d=os.path.dirname(m.__file__)
        for sub in ['Qt5/plugins','Qt6/plugins','plugins']:
            c=os.path.join(d,sub)
            if os.path.isdir(c) and os.path.isdir(os.path.join(c,'platforms')):
                dirs.append(os.path.normpath(c)); break
    except Exception: pass
seen=set()
for p in dirs:
    n=os.path.normcase(os.path.abspath(p))
    if n not in seen: seen.add(n); print(p)
"#;

#[cfg(windows)]
fn no_window(c: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    c.creation_flags(CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
fn no_window(_c: &mut Command) {}

fn detect_qt_plugin_dirs(python: &str) -> Vec<String> {
    let mut c = Command::new(python);
    c.arg("-c").arg(QT_PLUGIN_PROBE).stdin(Stdio::null());
    no_window(&mut c);
    match c.output() {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// 构造 Nuitka 子进程环境变量:
/// - `CL=/utf-8`        MSVC 以 UTF-8 编译生成的 C 源码 (解决中文路径 C4819/C2001)
/// - `NUITKA_CACHE_DIR` 缓存重定向到 `<输出目录>/.nuitka_cache`, 并预创建目录
/// - `QT_PLUGIN_PATH` / `QT_QPA_PLATFORM_PLUGIN_PATH`  自动探测的 Qt 插件目录
fn build_env(cfg: &BuildConfig, python: &str, tx: &Sender<LogMsg>) -> Vec<(String, String)> {
    let mut envs: Vec<(String, String)> = Vec::new();

    #[cfg(windows)]
    envs.push(("CL".into(), "/utf-8".into()));

    // 输出目录: 未填写时回退到 <脚本目录>/dist
    let out = cfg.output_dir.trim();
    let out_dir = if !out.is_empty() {
        PathBuf::from(out)
    } else {
        let parent = std::path::Path::new(cfg.script.trim())
            .parent()
            .map(|p| p.to_path_buf());
        match parent {
            Some(p) if !p.as_os_str().is_empty() => p.join("dist"),
            _ => PathBuf::new(),
        }
    };
    if !out_dir.as_os_str().is_empty() {
        let abs = if out_dir.is_absolute() {
            out_dir
        } else {
            std::env::current_dir().unwrap_or_default().join(out_dir)
        };
        let cache = abs.join(".nuitka_cache");
        let _ = std::fs::create_dir_all(&cache);
        let cache_s = cache.to_string_lossy().into_owned();
        let _ = tx.send(LogMsg::Line(format!("[环境] Nuitka 缓存目录: {cache_s}")));
        envs.push(("NUITKA_CACHE_DIR".into(), cache_s));
    }

    // Qt 插件目录 (修复 PySide6/PyQt5 在新版 Python 上的插件布局问题)
    if !python.is_empty() {
        let dirs = detect_qt_plugin_dirs(python);
        if !dirs.is_empty() {
            let sep = if cfg!(windows) { ";" } else { ":" };
            let _ = tx.send(LogMsg::Line(format!(
                "[环境] Qt 插件目录: {}",
                dirs.join(", ")
            )));
            envs.push(("QT_PLUGIN_PATH".into(), dirs.join(sep)));
            envs.push(("QT_QPA_PLATFORM_PLUGIN_PATH".into(), dirs[0].clone()));
        }
    }

    envs
}

pub fn run_build(cfg: BuildConfig, tx: Sender<LogMsg>, stop: Arc<AtomicBool>) {
    let script = cfg.script.trim();
    if !script.is_empty() && !std::path::Path::new(script).exists() {
        let _ = tx.send(LogMsg::Error(format!(
            "打包被中止: 主脚本文件不存在 ({script})"
        )));
        let _ = tx.send(LogMsg::Done(-1));
        return;
    }
    if !cfg.icon.is_empty() && !std::path::Path::new(&cfg.icon).exists() {
        let _ = tx.send(LogMsg::Error(format!("图标文件不存在 ({})", cfg.icon)));
        let _ = tx.send(LogMsg::Done(-1));
        return;
    }

    let (cmd, blocked) = build_command(&cfg);
    if cmd.is_empty() {
        let _ = tx.send(LogMsg::Error(
            "找不到可用的 Python 解释器 (需已安装 Nuitka)".into(),
        ));
        let _ = tx.send(LogMsg::Done(-1));
        return;
    }
    if !blocked.is_empty() {
        let _ = tx.send(LogMsg::Warn(format!(
            "已忽略 UI 已管控的高级参数: {} (请使用表单对应字段)",
            blocked.join(", ")
        )));
    }

    if cfg.mode == "onefile" {
        if let Some(p) = resolve_python() {
            if !ensure_onefile_compression(&p, &tx, stop.clone()) {
                let _ = tx.send(LogMsg::Done(-2));
                return;
            }
        }
    }

    let masked: Vec<String> = cmd.iter().map(|a| mask_path_arg(a)).collect();
    let _ = tx.send(LogMsg::Cmd(masked.join(" ")));

    let python = cmd[0].clone();
    let envs = build_env(&cfg, &python, &tx);

    let cwd = std::path::Path::new(script).parent();
    run_process(&cmd, cwd, &tx, stop, true, &envs);
}

// 消除未用警告
#[allow(dead_code)]
fn _unused_child(_c: Child) {}
