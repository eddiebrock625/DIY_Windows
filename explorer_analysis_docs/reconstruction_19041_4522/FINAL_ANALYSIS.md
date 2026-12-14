# Explorer 10.0.19041.4522 最终静态重建结论

## 结论

`explorer_src` 不是 Windows Explorer 的可靠泄露/还原源码。它是概念级原型或伪实现：能够表达“桌面、任务栏、窗口”等表面结构，但缺少目标二进制真实的 Shell32 私有桌面对象、Tray 多接口单例、TaskBand 两阶段初始化、跨进程 PIDL、window band、DWM 私有缩略图以及大量内部 COM 服务。

本目录中的 `.cpp` 是根据 `C:\Windows\explorer.exe` 版本 `10.0.19041.4522` 静态重建的核心源码。它能用于理解控制流、对象关系和未公开 API 契约，但不是微软原始源码，也不是可直接替换系统 Explorer 的工程。

## 目标绑定

- SHA-256：`988A56D897915315EEF9CA679B3BC8ADFCECF5E227AEA99AAA1817620520E97E`
- ImageBase：`0x140000000`
- Entry：`0x1400A2940`
- IDA 函数总数：15695
- 有名称函数：1084
- 私有/序号导入候选：203
- 最终九轮指定目标均成功反编译；Round 8 为 84/84 个接口方法，Round 9 为 16/16 个消息辅助函数。

## 主控制流

```text
start 0x1400A2940
  -> CRT wrapper 0x1400A27C0
  -> WinMain 0x140023350
     -> process mode parser 0x1400AA63C
     -> Shell32 #899 initialize mode
     -> [ShellHost mode 3]
        -> ShellDDEInit(1), Shell32 #188
        -> SHCreateThread(callback=TrayInit, worker=Tray loop)
        -> SHCreateDesktop(Tray+0xA8), Shell32 #200
        -> SHDesktopMessageLoop, Shell32 #201
        -> TaskBand/Tray cleanup
        -> ShellDDEInit(0)
```

进程模式包括普通文件夹请求、Shell host、普通 COM factory、默认 Explorer 窗口和控制面板 Explorer host factory。命令行使用自定义逗号/等号 tokenizer，并非 `CommandLineToArgvW`。

## Tray 与 TaskBand

- 全局 Tray 单例：`0x140434820`，最小尺寸 `0x328`；
- 构造函数：`sub_140015BCC`；
- `Shell_TrayWnd` WndProc 桥：`sub_14007DD80`；
- 真实消息处理器：`sub_1400646E0`，4168 字节；
- Tray 对象包含 9 张主/嵌入接口虚表；
- `SHCreateDesktop` 接收 Tray `+0xA8` 的七槽双向桥接接口；
- TaskBand 第一阶段：`sub_14002CB3C`；
- TaskBand delayed init：`sub_14002BF38`；
- TaskBand cleanup：`sub_1402ABD4C`。

任务栏会枚举已存在窗口，结合 `GetWindowBand`、USER32 #2574、可见性、owner、`WS_EX_APPWINDOW` 和 `WS_EX_TOOLWINDOW` 决定是否创建 TaskBand 对象。

## 跨进程 PIDL 与共享块

`/IDLIST` 的精确参数格式：

```text
:<decimal shared-block handle>:<decimal owner process id>
```

读取使用 SHCORE #184，复制后用 #186 解锁，WinMain 清理时用 #187 释放。私有 Tray 消息 `0x4EE` 也使用同一套生命周期，说明这是 Explorer 内部通用 IPC 块契约。

## 已确认身份

| GUID | 本机确认语义 |
|---|---|
| `{C2F03A33-21F5-47FA-B4BB-156362A2F239}` | Immersive Shell CLSID |
| `{6D5140C1-7436-11CE-8034-00AA006009FA}` | `IServiceProvider` |
| `{660B90C8-73A9-4B58-8CAE-355B7F55341B}` | Start menu cache CLSID (`appresolver.dll`) |
| `{2B84C20E-AD23-4DDF-93DB-05FFBD7EFCA5}` | `GUID_SESSION_DISPLAY_STATUS` |
| `{6D67E846-5B9C-4DB8-9CBC-DDE12F4254F1}` | `ITrayDeskBand`, Tray `+0x10` |
| `{8EC4FC3A-DDB1-4E84-A7FC-210EC0FFEE84}` | `IImmersiveSystemModeNotification`, Tray `+0x28` |
| `{22BA7CC0-8E75-484F-844E-0B6D74105413}` | `IGlobalRudeWindowNotifications`, Tray `+0x30` |

其余 GUID 的数值已精确恢复，但没有可靠公开语义名，因此保留 `AnalystUnknown*`，不虚构官方名称。

## 主要未公开 API

- Shell32：#181 `RegisterShellHook`、#188 `ShellDDEInit`、#200 `SHCreateDesktop`、#201 `SHDesktopMessageLoop`；
- Shell32 未命名序号：#764、#790、#792、#850、#866、#885、#894、#895、#896、#899、#906、#907；
- SHCORE：#184/#186/#187 共享块生命周期、#190 feature/config descriptor、#200 GUID 文本解析；
- USER32：#2521 `GetProcessUIContextInformation`、#2574 Shell/immersive window 分类、#2611 Shell 行为设置；
- DWM：`DwmpActivateLivePreview`、`DwmpQueryThumbnailType`、`DwmpRegisterThumbnail`、graphics stream 139/140/141；
- API set：`CreateWindowInBand`、`GetWindowBand`；
- DComp #1046 转发 `win32u.NtDCompositionGetFrameStatistics`。

完整 203 项清单位于 `private_import_inventory.csv`，原型与置信度位于 `private_api_contracts.h` 和 `PRIVATE_API_ANALYSIS.md`。

## 源码文件

- `explorer_19041_4522_reconstructed.cpp`：统一入口；
- `command_line_reconstructed.cpp`：命令行、模式、PIDL IPC；
- `shell_host_reconstructed.cpp`：WinMain/Shell host 生命周期；
- `tray_host_reconstructed.cpp`：Tray 单例与线程启动；
- `tray_interfaces_reconstructed.cpp`：主 WndProc 和桌面桥；
- `tray_lifecycle_reconstructed.cpp`：创建、销毁、共享消息；
- `taskband_reconstructed.cpp`：TaskBand 初始化与清理；
- `task_window_reconstructed.cpp`：窗口筛选与 TaskBand 对象创建；
- `tray_thumbnail_reconstructed.cpp`：window band 与 DWM 缩略图；
- `window_dispatch_reconstructed.cpp`：Win32/C++ 对象消息桥。

## 不能恢复的内容

- 微软原始局部变量、类名、注释和头文件组织；
- 优化器内联、合并或删除前的源码边界；
- 未公开接口的官方名称（没有符号/注册信息时）；
- 15695 个函数的逐个完整重写。

因此，本成果是“核心 Explorer Shell/Tray/TaskBand 的高置信静态源码重建”，而不是声称拥有 Windows Explorer 原始源码。
