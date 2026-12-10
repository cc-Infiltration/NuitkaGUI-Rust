#![allow(dead_code)]
//! 环境依赖检查: Nuitka / C 编译器 (MSVC / MinGW64 / GCC / Clang) / UPX / zstandard。

use anyhow::Result;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use crate::builder::{parse_version, resolve_python};

/// 所有探测命令统一走这里: Windows 下隐藏控制台, 避免环境检查时弹出一堆黑窗
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;

    let mut c = std::process::Command::new(program);
    c.stdin(std::process::Stdio::null());
    #[cfg(windows)]
    c.creation_flags(0x08000000); // CREATE_NO_WINDOW
    c
}

// ---- 常量 ----

pub const MIN_NUITKA_VERSION: (u32, u32, u32) = (4, 3, 3);

#[cfg(windows)]
const MINGW_COMMON: &[&str] = &[
    r"C:\msys64\mingw64\bin\gcc.exe",
    r"C:\msys2\mingw64\bin\gcc.exe",
    r"C:\mingw64\bin\gcc.exe",
    r"C:\MinGW\bin\gcc.exe",
    r"C:\TDM-GCC-64\bin\gcc.exe",
];

// ---- Nuitka / Python / zstandard / UPX ----

/// 返回 "版本 (解释器)", 必须与构建时用的是同一个解释器, 避免多套 Python 窜台
pub fn check_python() -> String {
    let python = match resolve_python() {
        Some(p) => p,
        None => return "未找到 Python".into(),
    };
    let out = command(&python)
        .args(["-c", "import sys;print(sys.version.split()[0])"])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let ver = String::from_utf8_lossy(&o.stdout).trim().to_string();
            format!("{ver}  ({})", python.display())
        }
        _ => "unknown".into(),
    }
}

/// 一个已发现的 Python 解释器
#[derive(Debug, Clone, Default)]
pub struct PythonInfo {
    pub path: PathBuf,
    pub version: String,
    pub source: String,
}

/// 多来源枚举 Python 解释器
pub fn find_pythons() -> Vec<PythonInfo> {
    // 解释器路径, 来源
    let mut cands: Vec<(PathBuf, String)> = Vec::new();

    // py 启动器登记的所有版本, 自带完整路径
    #[cfg(windows)]
    if let Some(py) = which("py") {
        if let Ok(o) = command(&py).arg("-0p").output() {
            let text = String::from_utf8_lossy(&o.stdout);
            let re = Regex::new(r"(?i)([A-Za-z]:\\[^\r\n]*?pythonw?\.exe)").unwrap();
            for c in re.captures_iter(&text) {
                cands.push((PathBuf::from(c[1].trim()), "py 启动器".into()));
            }
        }
    }

    // 2) where 枚举 PATH 中所有同名解释器 (PATH 里可能有多套)
    // 不含 py.exe: 它是启动器不是解释器
    #[cfg(windows)]
    for name in ["python.exe", "python3.exe"] {
        let out = command("where").arg(name).output();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            for line in text.lines() {
                let p = PathBuf::from(line.trim());
                if p.is_file() {
                    cands.push((p, "PATH".into()));
                }
            }
        }
    }
    #[cfg(not(windows))]
    for name in ["python3", "python"] {
        if let Some(p) = which(name) {
            cands.push((p, "PATH".into()));
        }
    }

    // Linux: 发行版常见位置 + PATH 目录里的 python3.x 本体 (Ubuntu 默认 /usr/bin/python3.12)
    #[cfg(not(windows))]
    {
        let mut dirs: Vec<PathBuf> = vec![
            PathBuf::from("/usr/bin"),
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/opt/python/bin"),
        ];
        if let Some(path_var) = std::env::var_os("PATH") {
            dirs.extend(std::env::split_paths(&path_var));
        }
        for d in dirs {
            collect_python_bins(&d, &mut cands);
        }
    }

    // 3) 注册表: 官方安装器登记, 即使没加进 PATH 也能找到
    #[cfg(windows)]
    for root in [
        r"HKLM\SOFTWARE\Python\PythonCore",
        r"HKCU\SOFTWARE\Python\PythonCore",
        r"HKLM\SOFTWARE\WOW6432Node\Python\PythonCore",
    ] {
        let out = command("reg")
            .args(["query", root, "/s", "/v", "ExecutablePath"])
            .output();
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            let re = Regex::new(r"(?im)^\s+ExecutablePath\s+REG_\w+\s+(.+)").unwrap();
            for c in re.captures_iter(&text) {
                cands.push((PathBuf::from(c[1].trim()), "注册表".into()));
            }
        }
    }

    // 4) 常见安装目录
    #[cfg(windows)]
    {
        let bases = [
            std::env::var_os("LOCALAPPDATA")
                .map(|v| PathBuf::from(v).join("Programs").join("Python")),
            std::env::var_os("ProgramFiles").map(PathBuf::from),
            std::env::var_os("USERPROFILE").map(PathBuf::from),
        ];
        for base in bases.into_iter().flatten() {
            collect_python_dirs(&base, &mut cands);
        }
        if let Ok(rd) = std::fs::read_dir("C:\\") {
            for e in rd.flatten() {
                if e.file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .starts_with("python")
                {
                    let exe = e.path().join("python.exe");
                    if exe.is_file() {
                        cands.push((exe, "常见目录".into()));
                    }
                }
            }
        }
    }

    // 去重 (同一解释器只留第一条来源), 探测失败的跳过
    let mut out: Vec<PythonInfo> = Vec::new();
    for (path, source) in cands {
        if !path.is_file() {
            continue;
        }
        // 启动器不是解释器, 列表只保留真实的 python.exe
        if path
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("py.exe"))
        {
            continue;
        }
        // WindowsApps 下是商店占位程序, 执行会拉起商店, 直接排除
        if path
            .to_string_lossy()
            .to_lowercase()
            .contains("\\windowsapps\\")
        {
            continue;
        }
        let key = path_key(&path);
        let dup = out.iter().any(|i| path_key(&i.path) == key);
        if dup {
            continue;
        }
        let version = python_version(&path);
        if version.is_empty() {
            continue;
        }
        // Nuitka 只支持 Python 3, Ubuntu 上的 python2 不纳入列表
        #[cfg(not(windows))]
        if !version.starts_with("3.") {
            continue;
        }
        out.push(PythonInfo {
            path,
            version,
            source,
        });
    }
    // 按版本号数值降序 (字符串比较会把 3.8 排在 3.12 前面)
    out.sort_by(|a, b| {
        let av = parse_version_tuple(&a.version).unwrap_or((0, 0, 0));
        let bv = parse_version_tuple(&b.version).unwrap_or((0, 0, 0));
        bv.cmp(&av)
    });
    out
}

#[cfg(windows)]
fn collect_python_dirs(base: &Path, out: &mut Vec<(PathBuf, String)>) {
    let rd = match std::fs::read_dir(base) {
        Ok(r) => r,
        Err(_) => return,
    };
    for e in rd.flatten() {
        let dir = e.path();
        if !dir.is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_lowercase();
        if !name.starts_with("python") {
            continue;
        }
        let exe = dir.join("python.exe");
        if exe.is_file() {
            out.push((exe, "常见安装目录".into()));
        }
    }
}

/// Linux: 目录下的 python / python3 / python3.12 本体 (排除 python3-config 这类工具)
#[cfg(not(windows))]
fn collect_python_bins(dir: &Path, out: &mut Vec<(PathBuf, String)>) {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(_) => return,
    };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        if !(name == "python" || name == "python3" || name.starts_with("python3.")) {
            continue;
        }
        if name.contains('-') || name.contains("config") {
            continue;
        }
        let path = e.path();
        if is_executable(&path) {
            out.push((path, "PATH".into()));
        }
    }
}

/// 去重键: Windows 大小写不敏感; Unix 解析软链 (python3 → python3.12 视为同一个)
fn path_key(p: &Path) -> String {
    #[cfg(windows)]
    {
        p.to_string_lossy().to_lowercase()
    }
    #[cfg(not(windows))]
    {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .into_owned()
    }
}

fn python_version(python: &Path) -> String {
    let out = command(python)
        .args(["-c", "import sys;print(sys.version.split()[0])"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    }
}

pub fn check_nuitka() -> (bool, String) {
    let python = match resolve_python() {
        Some(p) => p,
        None => return (false, "未检测到".into()),
    };
    // 优先 importlib.metadata
    let out = command(&python)
        .args([
            "-c",
            "import importlib.metadata as m;print(m.version('nuitka'))",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !v.is_empty() {
                return (true, v);
            }
        }
        _ => {}
    }
    // 回退: nuitka --version
    let out2 = command(&python)
        .args(["-m", "nuitka", "--version"])
        .output();
    match out2 {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout);
            let stderr = String::from_utf8_lossy(&o.stderr);
            let text = format!("{stdout}\n{stderr}");
            if let Some(v) = parse_version(&text) {
                return (true, v);
            }
            (false, "未检测到".into())
        }
        Err(_) => (false, "未检测到".into()),
    }
}

pub fn check_zstandard() -> (bool, String) {
    let python = match resolve_python() {
        Some(p) => p,
        None => return (false, "未安装".into()),
    };
    let out = command(&python)
        .args([
            "-c",
            "import importlib.metadata as m;print(m.version('zstandard'))",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => {
            let v = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !v.is_empty() {
                return (true, v);
            }
            (false, "未安装".into())
        }
        _ => (false, "未安装".into()),
    }
}

pub fn check_upx() -> bool {
    which("upx").is_some()
}

/// 判断路径是否为可执行文件 (Windows 只看文件存在, Unix 还要求可执行位)
fn is_executable(p: &Path) -> bool {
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

fn which(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd"]
    } else {
        &[""]
    };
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

pub fn python_requires_msvc() -> bool {
    // 简化: 仅判断 sys.version_info >= (3,13)
    let python = match resolve_python() {
        Some(p) => p,
        None => return false,
    };
    let out = command(&python)
        .args(["-c", "import sys;print(sys.version_info[:2])"])
        .output();
    #[cfg(windows)]
    {
        if let Ok(o) = out {
            let text = String::from_utf8_lossy(&o.stdout);
            if text.contains("(3, 13)") || text.contains("(3, 14)") || text.contains("(3, 15)") {
                return true;
            }
        }
    }
    let _ = out;
    false
}

// ---- MSVC 检测 ----

#[cfg(windows)]
pub fn find_msvc() -> Vec<MsvcInfo> {
    let mut results: Vec<MsvcInfo> = Vec::new();

    // 1) vswhere JSON
    if let Some(pf86) = std::env::var_os("ProgramFiles(x86)") {
        let vswhere = Path::new(&pf86)
            .join("Microsoft Visual Studio")
            .join("Installer")
            .join("vswhere.exe");
        if vswhere.exists() {
            let out = command(&vswhere)
                .args(["-products", "*", "-format", "json", "-utf8"])
                .output();
            if let Ok(o) = out {
                if o.status.success() {
                    let text = String::from_utf8_lossy(&o.stdout);
                    if let Ok(list) = serde_json::from_str::<Vec<serde_json::Value>>(&text) {
                        for inst in list {
                            if inst.get("isComplete").and_then(|v| v.as_bool()) != Some(true) {
                                continue;
                            }
                            let install_path =
                                match inst.get("installationPath").and_then(|v| v.as_str()) {
                                    Some(p) => p,
                                    None => continue,
                                };
                            let msvc_tools = Path::new(install_path)
                                .join("VC")
                                .join("Tools")
                                .join("MSVC");
                            if let Some(cl) = collect_cl_paths(&msvc_tools) {
                                let version = inst
                                    .get("catalog")
                                    .and_then(|c| c.get("productLineVersion"))
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("?");
                                let display = inst
                                    .get("displayName")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("Visual Studio")
                                    .to_string();
                                results.push(MsvcInfo {
                                    cl_path: cl,
                                    display: format!("{display} ({version})"),
                                    version_str: String::new(),
                                    release: "MSVC".into(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    // 2) PATH 里的 cl.exe
    if let Some(cl) = which("cl") {
        let exists = !results.iter().any(|r| paths_equal(&r.cl_path, &cl));
        if exists {
            results.push(MsvcInfo {
                cl_path: cl,
                display: "PATH 中的 cl.exe".into(),
                version_str: String::new(),
                release: "MSVC".into(),
            });
        }
    }

    // 补全版本与 Release 名
    for r in &mut results {
        if let Some((ver, release)) = probe_cl_version(&r.cl_path) {
            r.version_str = ver;
            r.release = release;
        }
    }

    // 按版本降序
    results.sort_by(|a, b| {
        let av: Vec<u32> = a
            .version_str
            .split('.')
            .filter_map(|x| x.parse().ok())
            .collect();
        let bv: Vec<u32> = b
            .version_str
            .split('.')
            .filter_map(|x| x.parse().ok())
            .collect();
        bv.cmp(&av)
    });

    results
}

#[cfg(windows)]
fn collect_cl_paths(base: &Path) -> Option<PathBuf> {
    if !base.exists() {
        return None;
    }
    let mut versions: Vec<_> = std::fs::read_dir(base)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .collect();
    versions.sort();
    versions.reverse();

    for v in &versions {
        for sub in [
            "bin/Hostx64/x64/cl.exe",
            "bin/Hostx64/x86/cl.exe",
            "bin/cl.exe",
        ] {
            let cand = v.join(sub);
            if cand.exists() {
                return Some(cand);
            }
        }
    }
    for sub in ["bin/Hostx64/x64/cl.exe", "bin/cl.exe", "cl.exe"] {
        let cand = base.join(sub);
        if cand.exists() {
            return Some(cand);
        }
    }
    None
}

#[cfg(windows)]
fn probe_cl_version(cl: &Path) -> Option<(String, String)> {
    let out = command(cl).output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let re = Regex::new(r"Version\s+(\d+)\.(\d+)\.(\d+)").unwrap();
    let caps = re.captures(&text)?;
    let major: u32 = caps[1].parse().ok()?;
    let minor: u32 = caps[2].parse().ok()?;
    let ver = format!("{major}.{minor}");
    let release = match (major, minor) {
        (19, m) if m >= 40 => "MSVC 2022+",
        (19, m) if m >= 30 => "MSVC 2022",
        (19, m) if m >= 20 => "MSVC 2019",
        (19, m) if m >= 10 => "MSVC 2017",
        (19, _) => "MSVC 2015",
        _ => "MSVC",
    }
    .into();
    Some((ver, release))
}

#[cfg(windows)]
fn paths_equal(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join("\\")
    };
    norm(a) == norm(b)
}

#[derive(Debug, Clone, Default)]
pub struct MsvcInfo {
    pub cl_path: PathBuf,
    pub display: String,
    pub version_str: String,
    pub release: String,
}

// ---- GCC / MinGW 检测 (Windows) ----

#[cfg(windows)]
pub fn find_gcc() -> Vec<GccInfo> {
    let mut results: Vec<GccInfo> = Vec::new();

    // 1) PATH
    for name in ["gcc", "x86_64-w64-mingw32-gcc"] {
        if let Some(p) = which(name) {
            results.push(GccInfo {
                path: p,
                source: "PATH".into(),
                version: String::new(),
                distro: String::new(),
            });
        }
    }

    // 2) 常见安装位置
    for c in MINGW_COMMON {
        let p = PathBuf::from(c);
        if p.exists() {
            results.push(GccInfo {
                path: p,
                source: "常见安装位置".into(),
                version: String::new(),
                distro: String::new(),
            });
        }
    }

    // 补全版本与发行版
    for r in &mut results {
        if let Ok(out) = command(&r.path).arg("--version").output() {
            let first = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .to_string();
            r.version = first;
        }
        let low = r.path.to_string_lossy().to_lowercase();
        r.distro = if low.contains("msys64") || low.contains("msys2") {
            "MSYS2 MinGW64".into()
        } else if low.contains("tdm") {
            "TDM-GCC".into()
        } else {
            "MinGW64".into()
        };
    }

    results
}

/// Linux/macOS: 探测 cc / gcc / clang (Nuitka 的 C 编译器)
#[cfg(not(windows))]
pub fn find_gcc() -> Vec<GccInfo> {
    let canonical = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mut results: Vec<GccInfo> = Vec::new();

    for name in ["cc", "gcc", "clang"] {
        let Some(p) = which(name) else { continue };
        let real = canonical(&p);
        // cc 通常是 gcc/clang 的软链, 按真实路径去重
        if results.iter().any(|r| canonical(&r.path) == real) {
            continue;
        }
        results.push(GccInfo {
            path: p,
            source: "PATH".into(),
            version: String::new(),
            distro: String::new(),
        });
    }

    for r in &mut results {
        if let Ok(out) = command(&r.path).arg("--version").output() {
            r.version = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
        }
        let real = canonical(&r.path);
        let name = real
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        r.distro = if name.contains("clang") {
            "Clang".into()
        } else {
            "GCC".into()
        };
    }

    results
}

#[derive(Debug, Clone, Default)]
pub struct GccInfo {
    pub path: PathBuf,
    pub source: String,
    pub version: String,
    pub distro: String,
}

// ---- 环境检查汇总 ----

#[derive(Debug, Clone)]
pub struct EnvCheckItem {
    pub name: String,
    pub status: String, // ok / warn / error
    pub detail: String,
    pub hint: String,
}

pub fn run_env_check() -> Vec<EnvCheckItem> {
    let mut items = Vec::new();

    let py_detail = check_python();
    let py_found = py_detail != "未找到 Python";
    items.push(EnvCheckItem {
        name: "Python 版本".into(),
        status: if py_found { "ok" } else { "error" }.into(),
        detail: py_detail,
        hint: if py_found {
            String::new()
        } else if cfg!(windows) {
            "请安装 Python 3, 并确保 py.exe / python 在 PATH 中".into()
        } else {
            "请安装 Python 3: sudo apt install python3 python3-pip".into()
        },
    });

    let (ok, ver) = check_nuitka();
    let (mut status, mut detail, mut hint) = ("ok", ver.clone(), String::new());
    if ok {
        // 版本门槛
        if let Ok(nums) = parse_version_tuple(&ver) {
            if nums < MIN_NUITKA_VERSION {
                status = "warn".into();
                detail = format!(
                    "{ver} (版本过旧, 建议 >= {}.{}.{})",
                    MIN_NUITKA_VERSION.0, MIN_NUITKA_VERSION.1, MIN_NUITKA_VERSION.2
                );
                hint = "升级 Nuitka: pip install -U nuitka".into();
            }
        }
    } else {
        status = "error".into();
        hint = "请安装: pip install nuitka".into();
    }
    items.push(EnvCheckItem {
        name: "Nuitka".into(),
        status: status.into(),
        detail,
        hint,
    });

    let (ok_z, zver) = check_zstandard();
    items.push(EnvCheckItem {
        name: "onefile 压缩 (zstandard)".into(),
        status: if ok_z { "ok" } else { "warn" }.into(),
        detail: zver,
        hint: if ok_z {
            String::new()
        } else {
            "onefile 模式下打包时会自动安装".into()
        },
    });

    #[cfg(windows)]
    {
        let msvc_required = python_requires_msvc();
        let msvc_list = find_msvc();
        if !msvc_list.is_empty() {
            for (i, m) in msvc_list.iter().enumerate() {
                let tag = if i == 0 { " ★首选" } else { "" };
                let detail = format!("{}{}\n  cl: {}", m.display, tag, m.cl_path.display());
                items.push(EnvCheckItem {
                    name: "MSVC".into(),
                    status: "ok".into(),
                    detail,
                    hint: String::new(),
                });
            }
        } else {
            let hint = if msvc_required {
                "请安装 Microsoft C++ Build Tools: winget install Microsoft.VisualStudio.2022.BuildTools"
            } else {
                ""
            };
            items.push(EnvCheckItem {
                name: "MSVC".into(),
                status: if msvc_required {
                    "error".into()
                } else {
                    "warn".into()
                },
                detail: "未检测到".into(),
                hint: hint.into(),
            });
        }

        if !msvc_required {
            let gcc_list = find_gcc();
            if !gcc_list.is_empty() {
                for (i, g) in gcc_list.iter().enumerate() {
                    let tag = if i == 0 { " (首选)" } else { "" };
                    items.push(EnvCheckItem {
                        name: format!("{}{}", g.distro, tag),
                        status: "ok".into(),
                        detail: format!("{}\n  来源: {}", g.path.display(), g.source),
                        hint: String::new(),
                    });
                }
            } else {
                items.push(EnvCheckItem {
                    name: "MinGW64".into(),
                    status: "warn".into(),
                    detail: "未找到".into(),
                    hint: "首次打包时 Nuitka 会自动下载".into(),
                });
            }
        }
    }

    #[cfg(not(windows))]
    {
        // Linux/macOS: C 编译器 + patchelf (Nuitka standalone 需要)
        let cc_list = find_gcc();
        if !cc_list.is_empty() {
            for (i, g) in cc_list.iter().enumerate() {
                let tag = if i == 0 { " ★首选" } else { "" };
                items.push(EnvCheckItem {
                    name: format!("{}{}", g.distro, tag),
                    status: "ok".into(),
                    detail: format!("{}\n  {}", g.version, g.path.display()),
                    hint: String::new(),
                });
            }
        } else {
            items.push(EnvCheckItem {
                name: "C 编译器".into(),
                status: "error".into(),
                detail: "未检测到 gcc / clang".into(),
                hint: "Ubuntu: sudo apt install gcc".into(),
            });
        }

        let has_patchelf = which("patchelf").is_some();
        items.push(EnvCheckItem {
            name: "patchelf".into(),
            status: if has_patchelf { "ok" } else { "warn" }.into(),
            detail: if has_patchelf {
                "已安装".into()
            } else {
                "未安装".into()
            },
            hint: if has_patchelf {
                String::new()
            } else {
                "单目录打包建议安装: sudo apt install patchelf".into()
            },
        });
    }

    items
}

fn parse_version_tuple(v: &str) -> Result<(u32, u32, u32)> {
    let parts: Vec<u32> = v.split('.').filter_map(|x| x.parse().ok()).collect();
    Ok((
        *parts.first().unwrap_or(&0),
        *parts.get(1).unwrap_or(&0),
        *parts.get(2).unwrap_or(&0),
    ))
}

// ---- Nuitka 内置插件扫描 ----

/// 插件名白名单正则
static PLUGIN_NAME_RE: &str = r"^[a-z0-9][a-z0-9_-]*$";

/// nuitka 包目录 (find_spec 解析, 不 import 插件代码)
fn nuitka_package_dir() -> Option<PathBuf> {
    let python = resolve_python()?;
    let code = "import importlib.util as u\n\
                s = u.find_spec('nuitka')\n\
                print(s.submodule_search_locations[0] if s and s.submodule_search_locations else '')\n";
    let mut c = command(&python);
    c.arg("-c")
        .arg(code)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let out = c.output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        return None;
    }
    let p = PathBuf::from(text);
    if p.is_dir() {
        Some(p)
    } else {
        None
    }
}

/// 静态扫描 nuitka/plugins/standard/*.py 里的 plugin_name 常量
/// (仅文本匹配, 不 import 插件模块, 不执行第三方代码)
pub fn list_nuitka_plugins() -> Vec<String> {
    let nuitka_dir = match nuitka_package_dir() {
        Some(d) => d,
        None => return Vec::new(),
    };
    let std_dir = nuitka_dir.join("plugins").join("standard");
    if !std_dir.is_dir() {
        return Vec::new();
    }

    let re = Regex::new(PLUGIN_NAME_RE).unwrap();
    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&std_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if !name.ends_with(".py") || name == "__init__.py" {
                continue;
            }
            // 跳过超大文件, 防止异常文件拖慢扫描
            if let Ok(md) = std::fs::metadata(&path) {
                if md.len() > 512 * 1024 {
                    continue;
                }
            }
            let content = match std::fs::read_to_string(&path) {
                Ok(c) => c,
                Err(_) => continue,
            };
            // 只匹配行首赋值 (允许缩进), 避免把注释/字符串里的示例算进来
            let assign = Regex::new(r#"(?m)^\s*plugin_name\s*=\s*['"]([^'"]+)['"]"#).unwrap();
            for c in assign.captures_iter(&content) {
                if let Some(m) = c.get(1) {
                    let v = m.as_str();
                    if re.is_match(v) && !names.iter().any(|x| x == v) {
                        names.push(v.to_string());
                    }
                }
            }
        }
    }
    names.sort();
    names.dedup();
    names
}

// ---- Python 脚本 import 分析 (AST, 对照 deps.py analyze_script_imports) ----

/// 用 Python 标准库 ast 做静态分析 (绝不执行目标代码):
/// - 递归进入项目内部依赖 (相对导入 / 项目根下的绝对导入)
/// - visited 防循环, 深度上限 10, 文件数上限 50, 单文件最多读 256KB
/// - 输出排序去重后的顶级模块名 (每行一个)
const IMPORT_ANALYZER: &str = r#"
import ast, os, sys
path = sys.argv[1]
MAX_DEPTH, MAX_FILES = 10, 50
root = os.path.dirname(os.path.abspath(path))
visited, modules, count = set(), set(), [0]

def parse(p):
    try:
        with open(p, 'r', encoding='utf-8', errors='replace') as f:
            src = f.read(256 * 1024)
    except OSError:
        return None
    try:
        return ast.parse(src, filename=p)
    except (SyntaxError, ValueError):
        return None

def extract(tree):
    top, rel, absi = set(), set(), set()
    for node in ast.iter_child_nodes(tree):
        if isinstance(node, ast.Import):
            for a in node.names:
                t = a.name.split('.')[0].lower()
                if t:
                    top.add(t)
                    if os.path.isfile(os.path.join(root, t + '.py')) or os.path.isdir(os.path.join(root, t)):
                        absi.add(a.name)
        elif isinstance(node, ast.ImportFrom):
            if node.level and node.level > 0:
                if node.module:
                    rel.add((node.level, node.module))
                else:
                    for a in node.names:
                        rel.add((node.level, a.name))
            elif node.module:
                t = node.module.split('.')[0].lower()
                if t:
                    top.add(t)
                    if os.path.isfile(os.path.join(root, t + '.py')) or os.path.isdir(os.path.join(root, t)):
                        absi.add(node.module)
                        for a in node.names:
                            absi.add(node.module + '.' + a.name)
    return top, rel, absi

def resolve_rel(cur, level, mod):
    base = os.path.dirname(cur)
    for _ in range(max(0, level - 1)):
        parent = os.path.dirname(base)
        if parent == base:
            return None
        base = parent
    parts = mod.split('.')
    d = base
    for part in parts[:-1]:
        d = os.path.join(d, part)
        if not os.path.isdir(d):
            return None
    py = os.path.join(d, parts[-1] + '.py')
    init = os.path.join(d, parts[-1], '__init__.py')
    if os.path.isfile(py):
        return os.path.abspath(py)
    if os.path.isfile(init):
        return os.path.abspath(init)
    return None

def walk(p, depth):
    if depth > MAX_DEPTH or count[0] >= MAX_FILES:
        return
    ap = os.path.abspath(p)
    if ap in visited:
        return
    visited.add(ap)
    count[0] += 1
    tree = parse(ap)
    if tree is None:
        return
    top, rel, absi = extract(tree)
    modules.update(top)
    for level, mod in rel:
        tgt = resolve_rel(ap, level, mod)
        if tgt and os.path.isfile(tgt):
            walk(tgt, depth + 1)
    for mod in absi:
        cand = os.path.join(root, *mod.split('.'))
        if os.path.isfile(cand + '.py'):
            walk(os.path.abspath(cand + '.py'), depth + 1)
        elif os.path.isfile(os.path.join(cand, '__init__.py')):
            walk(os.path.abspath(os.path.join(cand, '__init__.py')), depth + 1)

walk(path, 0)
for m in sorted(modules):
    print(m)
"#;

/// AST 分析主脚本及其项目内部依赖, 返回去重排序的顶级模块名(小写)
pub fn analyze_script_imports(script_path: &str) -> Vec<String> {
    if script_path.is_empty()
        || !script_path.to_lowercase().ends_with(".py")
        || !Path::new(script_path).is_file()
    {
        return Vec::new();
    }
    let python = resolve_python().unwrap_or_else(|| PathBuf::from("python"));
    let mut c = command(&python);
    c.arg("-c")
        .arg(IMPORT_ANALYZER)
        .arg(script_path)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    match c.output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_lowercase())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// 顶级模块名 → Nuitka 插件名 (deps.py _MODULE_TO_PLUGIN, 一对一)
const MODULE_TO_PLUGIN: &[(&str, &str)] = &[
    // GUI 框架
    ("pyside6", "pyside6"),
    ("pyside2", "pyside2"),
    ("pyqt6", "pyqt6"),
    ("pyqt5", "pyqt5"),
    ("tkinter", "tk-inter"),
    ("turtle", "tk-inter"),
    ("kivy", "kivy"),
    ("pywebview", "pywebview"),
    ("gi", "gi"),
    // 数据科学
    ("numpy", "numpy"),
    ("matplotlib", "matplotlib"),
    ("scipy", "numpy"),
    ("tensorflow", "tensorflow"),
    ("torch", "torch"),
    ("transformers", "transformers"),
    ("spacy", "spacy"),
    // 并发/网络
    ("trio", "trio"),
    ("gevent", "gevent"),
    ("eventlet", "eventlet"),
    ("multiprocessing", "multiprocessing"),
    ("playwright", "playwright"),
];

/// 把命中的模块映射为插件名 (去重、排序)
pub fn plugins_from_modules(modules: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for m in modules {
        if let Some((_, plugin)) = MODULE_TO_PLUGIN.iter().find(|(k, _)| k == m) {
            let p = (*plugin).to_string();
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// 主脚本 import → 建议勾选的插件名
pub fn suggest_plugins_from_imports(script_path: &str) -> Vec<String> {
    plugins_from_modules(&analyze_script_imports(script_path))
}

// ---- Nuitka 安装 ----

use crossbeam_channel::Sender;

pub fn install_nuitka(
    upgrade: bool,
    tx: &Sender<crate::builder::LogMsg>,
    stop: Arc<AtomicBool>,
) -> i32 {
    use crate::builder::{run_process, LogMsg};
    let python = resolve_python().unwrap_or_else(|| PathBuf::from("python"));
    let mut cmd = vec![
        python.to_string_lossy().into_owned(),
        "-m".into(),
        "pip".into(),
        "install".into(),
    ];
    if upgrade {
        cmd.push("-U".into());
    }
    // Debian/Ubuntu 系统 Python 受 PEP 668 保护, 需要显式放行才能装包
    let pep = crate::builder::pip_extra_flags(&python);
    if !pep.is_empty() {
        let _ = tx.send(LogMsg::Warn(
            "[Nuitka] 系统 Python 受 PEP 668 管理, 使用 --break-system-packages 安装".into(),
        ));
    }
    cmd.extend(pep);
    cmd.push("nuitka".into());

    let label = if upgrade { "升级" } else { "安装" };
    let _ = tx.send(LogMsg::Line(format!("[Nuitka {label}] {}", cmd.join(" "))));

    let code = run_process(&cmd, None, tx, stop.clone(), false, &[]);
    if code != 0 && stop.load(std::sync::atomic::Ordering::Relaxed) {
        return -2;
    }
    code
}

// 让 crossbeam-channel::Sender 在本模块可引用
#[allow(dead_code)]
fn _unused() -> Sender<crate::builder::LogMsg> {
    let (tx, _) = crossbeam_channel::unbounded();
    tx
}
