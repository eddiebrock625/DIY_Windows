# DIY Windows

> 一个面向 Windows 10/11 的桌面深度自定义与底层 Shell 研究工程合集。  
> 核心目标是让 Windows 桌面成为一个可自由编辑、可插件化扩展、可自动化的交互空间。

## 项目结构

```text
DIY_windows/
├── desktop-engine/          # Rust 通用桌面交互引擎（v0.7.0）
├── 颜色文件夹/               # 原生 C++ 文件夹颜色标记与 Explorer 属性排序/分组工具（v1.0 RC）
├── 回收站/                   # 基于 AutoHotkey v2 的桌面顶角隐藏热区工具（回收站投放 & 快捷启动）
├── explorer_src/            # Windows explorer.exe 架构与核心宿主代码重构研究
├── explorer_analysis_docs/  # explorer.exe (19041.4522) IDA 自动化分析脚本、证据数据与重构审计
├── winlogon_src/            # Windows winlogon.exe 会话与登录流程重构研究
├── winlogon_analysis_docs/  # winlogon.exe 分析文档
└── file/                    # 整体架构设计、开发交接报告与技术调研文档
```

## 核心模块简介

### 1. `desktop-engine/` — DIY Desktop Engine（Rust）
Windows 10/11 通用桌面交互引擎（基线 Windows 10 1809+），采用六层模块化设计：
- **区域层**：多显示器、DPI、坐标、点击与 OLE 文件拖放
- **事件层**：本机 JSONL 事件流、动画绑定与有界日志
- **提供器层**：统一的 `provider + parameters` 动作模型
- **Studio 控制台**：图形化运行控制、Windows 图标网格吸附、多显示器布局与样式管理
- **Physics 协议**：有界、版本化的进程外物理动效控制接口
- **Resource Governor**：持续监控 RAM/句柄/GDI/USER，超限时自动降级并安全回退原生桌面

详见 [`desktop-engine/README.md`](desktop-engine/README.md)。

### 2. `颜色文件夹/` — 文件夹颜色原生工具（C++ / PowerShell）
通过 Windows 原生 `SHGetSetFolderCustomSettings` / `desktop.ini` 与 Windows Property System 实现：
- 静态链接 x64 C++ 原生核心，无常驻后台进程、不向 Explorer 注入 DLL
- 支持右键菜单一键上色/恢复、内置 `classic` / `pastel` / `vivid` / `dark` 4 套配色预设
- 支持资源管理器原生“排序方式 → 颜色”与“分组依据 → 颜色”

详见 [`颜色文件夹/README.md`](颜色文件夹/README.md)。

### 3. `回收站/` — 桌面热角交互工具（AutoHotkey v2）
在屏幕顶部提供两个 `160 × 160` 隐藏热区（需自行安装 [AutoHotkey v2](https://www.autohotkey.com/)）：
- **左上角**：拖入文件时泛光高亮并调用系统回收站删除；右键直接打开原生回收站
- **右上角**：右键快速启动起始页应用

详见 [`回收站/README.md`](回收站/README.md)。

### 4. Windows Shell 底层分析（`explorer_*` / `winlogon_*` / `file/`）
- 包含针对 Windows 10 `19041.4522` 版本 `explorer.exe` 的多轮 IDA Python 证据提取脚本、结构化 JSON 数据、重构源码与审计报告。
- 包含 `winlogon.exe` 会话与 Shell 启动流程的符号分析与重构研究。
- `file/` 目录收录了项目演进过程中的统一后端设计、前端网格打磨与交接报告。

> 注：本仓库已通过 `.gitignore` 排除本地 IDE 配置（`.idea/`）、本机注册表备份（`backups/`）、第三方运行时安装包（`autohotkey/`）、IDA 二进制缓存（`*.i64`）及编译/打包产物（`dist/`、`bin/`、`*.exe` 等）。

## License

本项目遵循根目录 [`LICENSE`](LICENSE) 中的开源协议。
