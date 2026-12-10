#![allow(dead_code)]
//! 配置持久化: JSON + SHA-256 校验和。
//!
//! 路径与 Python 版一致 (`~/.nuitka_gui/config.json`), 两边可互相读取。

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// 配置结构。字段名与 Python 版保持一致。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub script: String,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub output_filename: String,
    #[serde(default = "default_mode")]
    pub mode: String, // onefile / onedir / module
    #[serde(default = "default_true")]
    pub console: bool,
    #[serde(default)]
    pub icon: String,
    #[serde(default)]
    pub plugins: Vec<String>,
    #[serde(default = "default_lto")]
    pub lto: String, // auto / yes / no
    #[serde(default = "default_jobs")]
    pub jobs: u32,
    #[serde(default)]
    pub remove_output: bool,
    #[serde(default)]
    pub data_dirs: Vec<String>,
    #[serde(default)]
    pub data_files: Vec<String>,
    #[serde(default)]
    pub include_packages: Vec<String>,
    #[serde(default)]
    pub include_modules: Vec<String>,
    #[serde(default)]
    pub exclude_modules: Vec<String>,
    #[serde(default)]
    pub company_name: String,
    #[serde(default)]
    pub product_name: String,
    #[serde(default)]
    pub file_version: String,
    #[serde(default)]
    pub product_version: String,
    #[serde(default)]
    pub file_description: String,
    #[serde(default)]
    pub copyright: String,
    #[serde(default)]
    pub extra_args: String,
    #[serde(default = "default_theme")]
    pub theme: String, // light / dark
    #[serde(default)]
    pub custom_compiler_dirs: Vec<String>,
    /// 手选的 Python 解释器完整路径; 留空 = 自动探测 (py.exe 优先)
    #[serde(default)]
    pub python: String,
}

fn default_mode() -> String {
    "onefile".into()
}
fn default_true() -> bool {
    true
}
fn default_lto() -> String {
    "auto".into()
}
fn default_jobs() -> u32 {
    4
}
fn default_theme() -> String {
    "light".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            script: String::new(),
            output_dir: String::new(),
            output_filename: String::new(),
            mode: default_mode(),
            console: true,
            icon: String::new(),
            plugins: Vec::new(),
            lto: default_lto(),
            jobs: default_jobs(),
            remove_output: false,
            data_dirs: Vec::new(),
            data_files: Vec::new(),
            include_packages: Vec::new(),
            include_modules: Vec::new(),
            exclude_modules: Vec::new(),
            company_name: String::new(),
            product_name: String::new(),
            file_version: String::new(),
            product_version: String::new(),
            file_description: String::new(),
            copyright: String::new(),
            extra_args: String::new(),
            theme: default_theme(),
            custom_compiler_dirs: Vec::new(),
            python: String::new(),
        }
    }
}

pub fn config_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".nuitka_gui")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

fn sha256_of(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().iter().map(|b| format!("{:02x}", b)).collect()
}

/// 加载结果: 配置 + 异常提示 (正常时为 None)
pub struct LoadOutcome {
    pub cfg: Config,
    pub warning: Option<String>,
}

/// 读取配置并校验完整性。
///
/// 分支:
/// - 文件不存在 → 默认配置, 无提示
/// - 校验和缺失 → 视为旧配置, 补写校验和后正常加载
/// - 校验和不匹配 / JSON 损坏 → 备份为 config.json.bak, 返回默认配置并给出提示
pub fn load_config_checked() -> LoadOutcome {
    let path = config_path();
    if !path.exists() {
        return LoadOutcome {
            cfg: Config::default(),
            warning: None,
        };
    }
    let raw = match std::fs::read(&path) {
        Ok(r) => r,
        Err(e) => {
            return LoadOutcome {
                cfg: Config::default(),
                warning: Some(format!("读取配置失败 ({e}), 已使用默认配置")),
            }
        }
    };

    let digest_path = path.with_extension("json.sha256");
    match std::fs::read_to_string(&digest_path) {
        Ok(expected) => {
            if expected.trim() != sha256_of(&raw) {
                let bak = backup_corrupt(&path);
                return LoadOutcome {
                    cfg: Config::default(),
                    warning: Some(format!(
                        "配置校验和不匹配 (文件可能被外部修改), 已备份到 {} 并恢复默认配置",
                        bak.display()
                    )),
                };
            }
        }
        Err(_) => {
            // 无校验和: 先确认 JSON 可解析, 再补写校验和
            if serde_json::from_slice::<Config>(&raw).is_ok() {
                let _ = std::fs::write(&digest_path, sha256_of(&raw));
            }
        }
    }

    match serde_json::from_slice::<Config>(&raw) {
        Ok(cfg) => LoadOutcome { cfg, warning: None },
        Err(e) => {
            let bak = backup_corrupt(&path);
            LoadOutcome {
                cfg: Config::default(),
                warning: Some(format!(
                    "配置格式损坏 ({e}), 已备份到 {} 并恢复默认配置",
                    bak.display()
                )),
            }
        }
    }
}

/// 兼容旧调用: 只取配置, 忽略提示
pub fn load_config() -> Config {
    load_config_checked().cfg
}

/// 备份损坏的配置并移除原文件, 避免每次启动重复报错
fn backup_corrupt(path: &Path) -> PathBuf {
    let bak = path.with_extension("json.bak");
    let _ = std::fs::copy(path, &bak);
    let _ = std::fs::remove_file(path);
    bak
}

/// 保存配置: 先写 tmp + 校验和, 再原子替换
pub fn save_config(cfg: &Config) -> Result<()> {
    std::fs::create_dir_all(config_dir()).ok();

    let content = serde_json::to_string_pretty(cfg).context("序列化配置失败")?;
    let raw = content.as_bytes();

    let tmp_path = config_path().with_extension("json.tmp");
    std::fs::write(&tmp_path, raw).context("写临时配置文件失败")?;

    let digest_path = config_path().with_extension("json.sha256");
    std::fs::write(&digest_path, sha256_of(raw)).context("写校验和失败")?;

    let final_path = config_path();
    std::fs::rename(&tmp_path, &final_path)
        .or_else(|_| {
            // 目标被占用或跨设备时退化为覆盖复制
            let _ = std::fs::remove_file(&final_path);
            std::fs::copy(&tmp_path, &final_path).and_then(|_| std::fs::remove_file(&tmp_path))
        })
        .context("原子替换配置文件失败")?;
    Ok(())
}

pub fn resolve_relative(p: &str) -> PathBuf {
    if p.is_empty() {
        return PathBuf::new();
    }
    PathBuf::from(p)
}

/// 版本号规范化: 去掉 V/v 前缀与空白, 只保留 `\d+(\.\d+)*`
pub fn sanitize_version(value: &str) -> String {
    let v = value.trim();
    if v.is_empty() {
        return String::new();
    }
    regex::Regex::new(r"[vV]?\s*(\d+(?:\.\d+)*)")
        .unwrap()
        .captures(v)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .unwrap_or_default()
}

/// 路径比较 (Windows 大小写不敏感)
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.components()
            .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
            .join("\\")
    };
    norm(a) == norm(b)
}
