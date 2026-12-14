# DIY Desktop Engine

Windows 10/11 通用桌面交互引擎。当前版本 `0.7.0`，最低基线为 Windows 10 1809（build 17763）。

引擎把桌面能力拆成六层：

1. 区域：显示器、DPI、坐标、点击与 OLE 文件拖放。
2. 事件：本机 JSONL 事件流、动画绑定和有界日志。
3. 提供器：统一的 `provider + parameters` 动作模型。
4. Studio：主程序的统一控制台，用于运行控制、Windows 图标网格吸附、多显示器布局、样式、动作和文件夹颜色。
5. Physics：有界、版本化的物理命令接口，允许用户创作逻辑在进程外控制桌面区域。
6. Resource Governor：连续监控 RAM、句柄、GDI/USER 和系统低内存，自动降级并在硬超限时安全回到原生桌面。

核心不再以“回收站/青柠”作为默认产品逻辑。默认配置只有一个中性的 `engine.emit` 通用区域；回收、网页、路径和文件夹颜色只是可选择的提供器或示例。

## 快速开始

便携包解压后直接双击 `diy-desktop-engine.exe`。不再需要逐个运行 CMD；控制台内可保存配置、启动/停止引擎、拖拽桌面模块并管理文件夹颜色。`FolderColor.exe` 是内部插件组件，不需要用户单独启动。

命令行：

```text
diy-desktop-engine.exe studio --config config.json
diy-desktop-engine.exe run --config config.json
diy-desktop-engine.exe validate --config config.json
diy-desktop-engine.exe doctor --config config.json
```

任意软件可直接调用受信任提供器：

```powershell
diy-desktop-engine.exe invoke --config config.json `
  --provider diywindows.folder-color.apply `
  --path "D:\资料" `
  --parameters '{"color":"blue"}'
```

## 内置提供器

- `engine.emit`：只发布动作生命周期事件。
- `windows.recycle`：使用 Windows Shell 回收项目。
- `windows.openUri`：打开 URI。
- `windows.openShell`：打开 `shell:` 目标。
- `windows.openPath`：打开文件或目录。

## 文件夹颜色

`plugins/folder-color` 随包集成经过独立测试的原生 `FolderColor.exe`、四套预设和七种颜色：

- `diywindows.folder-color.apply`
- `diywindows.folder-color.restore`

它作为普通受信任插件注册；引擎核心不包含颜色业务逻辑。着色仍使用 Windows 原生 `desktop.ini` / Shell 机制，保留原程序的事务恢复、路径隔离和 RAM 上限。

## 插件安全边界

- 插件目录和可执行文件必须位于配置允许的目录内，拒绝路径逃逸。
- 可执行动作只对 `trustedPluginIds` 中的插件开放。
- 直接传递参数数组，不通过 Shell 拼接命令。
- 动作 ID 必须位于插件自己的命名空间。
- 单动作具有超时、参数数目、枚举值和最大路径数量限制。
- 插件进程树具有 Job 内存、活动进程数和 CPU 硬上限，并共享全局并发/聚合内存预算；回收站和打开 URI/路径/Shell 目标也在可取消的同 EXE 隔离进程中执行。
- 动作队列同时限制请求数和路径/参数总字节，不会因长路径或多区域放大为无界 RAM。
- 插件仍以当前用户权限运行；引擎保持 `asInvoker`、`uiAccess=false`，不会自动提权。

第三方本地可执行插件不是安全沙箱。只应信任自己或已审核来源的程序集。

## Studio

Studio 只绑定随机的 `127.0.0.1` 端口，使用随机会话令牌，后端执行完整配置校验并原子替换文件。它通过当前主程序的隐藏后台实例运行桌面引擎，并用 Windows 会话事件优雅停止；不新增服务、计划任务、UAC 或 UIPI 权限。关闭页面中的“关闭控制台”后设计器服务退出，桌面引擎是否继续运行由用户明确控制。

`iconGrid` 布局使用目标显示器当前 DPI 下的 Windows 图标间距，坐标是从 0 开始的整数列和行，宽高是整数槽位跨度。Studio 会显示目标显示器、工作区、DPI 和实际网格容量；拖动、新建与方向键移动都只会落入空闲槽位。后端在保存、命令行校验和运行时再次执行权威分配，外部 JSON 不能制造重叠的固定网格窗口。系统指标描述 Windows 网格，不读取或改写 Explorer 中已有快捷方式的位置。

保存配置会创建上一版、last-known-good 和内置中性 factory-safe 快照，并在引擎运行时通过专用就绪握手自动热切换。候选进程超时会被终止，新配置无法启动时按安全链恢复；全部候选失败时保持引擎停止。“Windows 安全模式”停止全部桌面层和动作，使系统回到未运行本软件的原生桌面状态。

实时事件流使用日志目录中的 `events.runtime.json` 发现随机端口和每实例令牌；动画宿主必须先认证。可直接使用 `scripts/watch-events.ps1` 作为接入参考。

详细协议：

- [配置与区域](docs/CONFIG.md)
- [插件协议](docs/PLUGIN_PROTOCOL.md)
- [Studio](docs/STUDIO.md)
- [事件协议](docs/EVENT_PROTOCOL.md)
- [物理交互协议](docs/PHYSICS_PROTOCOL.md)
- [商业化边界](docs/COMMERCIAL_READINESS.md)

## 权限与兼容

- Windows 10 1809+、Windows 11。
- x64 主发布目标；x86 引擎可在 WOW64 下运行。
- 静态 CRT，不依赖 VC++ Redistributable。
- 不修改 UAC/UIPI 策略，不自动申请管理员权限。
- FolderColor 的普通着色不需要管理员权限；它独立的 Explorer 属性架构安装仍遵循原程序集权限合同。
