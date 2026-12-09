# NuitkaGUI · Rust 版

[Nuitka](https://nuitka.net/) 的图形化打包工具，使用 **Rust + egui/eframe** 重写，界面布局与配色对照 PySide6 原版实现，可把 Python 程序一键打包为 Windows 可执行文件。

- GUI：eframe / egui 0.33
- 配置：`~/.nuitka_gui/config.json`（与 Python 版共用，带 SHA-256 校验）
- 运行时依赖：Python 3.10+、Nuitka `>=4.2.1,<4.3.0`

## 功能

- **三种打包模式**：单文件（`--onefile`）/ 单目录（`--standalone`）/ 模块（`--module`）
- **插件自动发现**：扫描 `nuitka/plugins/standard/*.py` 的 `plugin_name`，按内置分组展示；Nuitka 升级新增的插件归入「其他 (自动发现)」，已移除的插件不再显示
- **智能勾选**：用 Python `ast` 对主脚本做静态分析（不执行代码），递归项目内部依赖，命中的模块映射为对应插件；未知模块直接舍弃
- **数据与模块**：数据目录 / 数据文件 / 包含包 / 包含模块 / 排除导入
- **Windows 元数据**：公司、产品名、文件版本、产品版本、描述、版权（版本号自动清洗）
- **环境自检**：Python / Nuitka / C 编译器检测，Nuitka 支持一键安装与升级
- **失败诊断**：17 条规则给出针对性建议，提取 traceback / MSVC 报错片段，日志自动跳到首个错误行
- **日志体验**：行级分级上色、命令回显脱敏、自动贴底滚动、固定高度可拖动日志面板
- **不卡界面**：构建在后台线程执行，取消时 `taskkill /T /F` 清理整棵进程树
- **安全加固**：配置 SHA-256 完整性校验（校验失败自动备份为 `config.json.bak` 并恢复默认）、打包前文件校验、高级参数黑名单、附加参数重复检测

## 构建与运行

```powershell
# 需 Rust 1.75+
cargo build --release

# 产物
target\release\nuitka_gui.exe
```

首次编译会拉取依赖，耗时较长；后续增量编译很快。

## 使用流程

1. 选择主脚本、输出目录、输出文件名与打包模式
2. 按需设置图标、LTO、并行任务数、控制台模式
3. 在「插件」页使用智能勾选，或手动勾选；补齐数据与元信息
4. 点击 **开始打包**；失败时根据日志建议与诊断弹窗修复

## 界面结构

```
菜单栏    文件 / 视图(亮色·暗色) / 帮助
项目      主脚本、输出目录、输出文件名 + 打包模式、控制台
页签      基本选项 | 插件 | 数据与模块 | 元信息 | 高级
日志      固定高度、可拖动分隔条、自动滚动、跳转首个错误
状态栏    三体动画 + 状态文字 + 开始打包 / 取消
```

## 项目结构

```text
src/
├── main.rs      入口、中文字体加载、窗口选项
├── app.rs       egui 界面、5 个页签、日志面板、构建线程通信
├── theme.rs     亮/暗配色，取自原版 styles/light.qss、dark.qss
├── builder.rs   命令构造、环境变量注入、子进程执行与取消
├── diagnose.rs  日志分级、失败诊断规则、错误片段提取
├── config.rs    配置读写、SHA-256 校验、版本号清洗
└── deps.rs      环境检查、编译器探测、插件发现、import AST 分析
```

## 关键实现说明

| 场景 | 做法 |
| --- | --- |
| 中文路径 / MSVC 报 C4819、C2001 | 子进程注入 `CL=/utf-8` |
| Nuitka 缓存权限问题 | 注入 `NUITKA_CACHE_DIR=<output>/.nuitka_cache` 并预创建 |
| Python 3.13+ Qt 插件找不到 | 探测 PySide6/PyQt 插件目录并注入 `QT_PLUGIN_PATH` |
| 输出乱码 / 日志丢行 | 子进程输出强制 UTF-8，读取用 `read_until` + lossy 解码 |
| 构建日志不完整 | 进程退出前先排空管道，再发送结束消息 |

## 与 Python 版的差异

- 「下载 MinGW64」按钮目前只输出提示日志，未实现真实下载（Nuitka 侧仍会通过 `--assume-yes-for-downloads` 自动获取）
- UPX 未安装时复选框的红色标记未实现
- 其余界面结构、配色、构建参数、日志与诊断行为均与原版对齐

## 常见问题

1. **编译报 C4819 / C2001**：已由 `CL=/utf-8` 处理；若仍出现，检查是否手工覆盖了 `CL` 环境变量
2. **日志出现 `\xb9\xa4` 之类转义**：说明子进程被强制 UTF-8 模式，检查是否设置了 `PYTHONUTF8=1`
3. **Scons 编译锁超时**：关闭其他打包窗口，或删除 `<输出目录>/.nuitka_cache` 后重试
4. **配置被重置**：若 `config.json` 校验和不匹配，程序会备份为 `config.json.bak` 并恢复默认，日志中会有提示

## License

派生自 [NuitkaGUI](https://github.com/cc-Infiltration/NuitkaGUI)，遵循 GNU General Public License v3.0。
