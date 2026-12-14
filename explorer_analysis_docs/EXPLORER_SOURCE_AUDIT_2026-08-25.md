# Explorer 重构源码可靠性与二进制交叉审计

## 1. 审计范围

本报告分析以下两类对象：

1. `D:\DIY_windows\explorer_src` 中的重构 C++ 文件；
2. 本机 `C:\Windows\explorer.exe` 的签名、PE 结构、导入表、入口点反汇编和静态字符串。

目标不是声称恢复微软源代码，而是区分：

- 可以直接从二进制确认的事实；
- 符合 Windows API 语义的实现；
- 只有架构意义的推测；
- 当前没有实现或实现错误的部分。

### 目标二进制身份

| 项目 | 值 |
|---|---|
| 文件 | `C:\Windows\explorer.exe` |
| 产品版本 | `10.0.19041.4522` |
| 文件大小 | `6,089,584` 字节 |
| SHA-256 | `988A56D897915315EEF9CA679B3BC8ADFCECF5E227AEA99AAA1817620520E97E` |
| Authenticode | 有效，签名者为 Microsoft Windows |
| 架构 | AMD64 |
| ImageBase | `0x140000000` |
| EntryPoint | `0x1400A2940` |
| PDB 记录 | `explorer.pdb`，RSDS GUID `{856510F4-87E9-3332-92CA-A01EE2036D39}`，Age 1 |

这些身份信息应当作为后续 IDA 数据库和分析结论的版本边界。其他 Windows 版本的 Explorer 实现可能不同。

## 2. 总结结论

`explorer_src` 不是微软 Explorer 的源代码，也不是可以证明与目标二进制对应的反编译重建。它是一份使用真实 Win32/COM 名称编写的概念性框架。

它有三种不同质量的内容：

| 内容 | 评价 |
|---|---|
| `pe_structure.json` 的段表和导入信息 | 与本机目标文件基本相符，具有二进制取证价值 |
| `IExplorerBrowser`、PIDL、窗口消息循环等总体思路 | API 方向基本合理，可作为教学草图 |
| 桌面、任务栏、托盘、IPC 和完整 Explorer 行为 | 大量缺失、空实现或错误，不可视为可靠重构 |

Visual C++ 语法检查已经失败。即使修复语法错误，工程仍会因为 Shell 辅助函数没有实现而无法链接。

第二轮 IDA 交叉验证进一步确认：真实 `explorer.exe` 的 Shell 宿主路径依赖 Shell32 私有序号接口、COM 对象、TaskBand 对象状态和专用桌面消息循环；它不是当前目录所呈现的三个简单窗口类加一个通用 `GetMessageW` 循环。

## 3. 重构代码的实际控制流

```mermaid
flowchart TD
    A[wWinMain] --> B[调用未实现的 InitializeExplorerCOM]
    B --> C[解析少量命令行参数]
    C --> D[调用未实现的 FindRunningShellTrayWindow]
    D -->|未找到 Shell_TrayWnd| E[创建伪 Progman]
    E --> F[仅注册桌面目录变化通知]
    D -->|未找到 Shell_TrayWnd| G[创建固定 48px 的伪任务栏]
    G --> H[注册 Shell Hook，但处理函数为空]
    D -->|已存在 Shell| I{是否 /select}
    I -->|是| J[调用未实现且参数错误的选择函数]
    I -->|否| K[创建 CabinetWClass]
    K --> L[尝试嵌入 IExplorerBrowser]
```

该流程只能表示作者对 Explorer 外部角色的概括，不能代表真实 Explorer 的内部调用图。

## 4. 编译验证

使用 Visual Studio 2022 MSVC 14.44 和 Windows SDK 10.0.26100.0 执行 `/Zs /W4` 语法检查，得到以下确定性错误：

| 文件与行 | 问题 | 正确方向 |
|---|---|---|
| `main.cpp:44` | 将单个 `wchar_t` 与字符串指针 `L"/"` 比较 | 应为字符常量 `L'/'` |
| `explorer_frame.cpp:127` | `FVF_DETAILS` 不存在 | `FOLDERSETTINGS.ViewMode` 应使用 `FVM_DETAILS` |
| `explorer_frame.cpp:141` | `IExplorerBrowser` 没有 `Refresh()` | 应取得活动 `IShellView` 后刷新，或采用有效的重新导航方案 |
| `desktop_host.cpp:17` | `SHChangeNotification_Unregister` 不存在 | 公共 API 为 `SHChangeNotifyDeregister` |
| `taskbar_host.cpp:100` | `L"C:\"` 是未终止字符串 | 字面量至少应写为 `L"C:\\"` |

编译器同时指出多处未使用参数。更关键的是，`shell_integration.h` 中 9 个函数只有声明，没有对应 `.cpp` 实现，包括 COM 初始化、PIDL 创建/释放、文件夹选择、Shell 窗口查找和 IPC。因此语法错误修完后仍会出现未解析外部符号。

## 5. 各模块源码分析

### 5.1 `main.cpp`

合理部分：

- 使用 `wWinMain` 和标准 Win32 消息循环；
- 区分 Shell 宿主与普通文件夹窗口这一总体方向合理；
- `/separate`、`/select` 字符串确实存在于目标二进制中。

主要问题：

- `CommandLineToArgvW` 接收到的是 `wWinMain` 的尾部命令行，而不是 `GetCommandLineW()` 返回的完整命令行，解析语义并不严谨；
- 文档声称支持 `/root` 和 `/factory`，代码没有解析；
- `EXPLORER_MODE_COM_FACTORY` 从未进入；
- `bNoUIView` 写入后从未读取；
- `/select` 分支把同一个完整路径同时作为文件夹和待选择项传入，不能表达父目录 PIDL 与子项 PIDL 的关系；
- 声明了 `SendOpenFolderMessageToShell`，实际没有调用；
- 创建桌面和任务栏后不检查返回值；
- `while (GetMessageW(...))` 没有区分 `-1` 错误，严谨写法应检查返回值大于零；
- Shell 宿主分支的两个 `WM_DESTROY` 处理函数都不发送 `WM_QUIT`。

### 5.2 `explorer_frame.cpp`

这里是全目录中最接近可发展原型的模块，因为 `CLSID_ExplorerBrowser` 和 `BrowseToIDList` 是真实公共 Shell API。

但当前实现仍只是最小外壳：

- 没有设置 `IServiceProvider`/站点对象；
- 没有注册 `IExplorerBrowserEvents`；
- 没有取得和维护活动 `IShellView`；
- 地址栏、Rebar、状态栏和导航窗格只有成员变量，没有创建；
- 布局函数却为不存在的顶部和底部控件预留了 40/20 像素；
- `WM_COMMAND` 和 `WM_NOTIFY` 处理函数为空；
- 浏览器控件初始化失败时，`WM_CREATE` 仍返回成功；
- 资源 ID 100 对应的图标资源不存在；
- `RefreshView()` 调用了接口中不存在的方法。

因此，修复编译和链接后，它最多可能成为嵌入系统 Shell View 的简易文件夹浏览窗口，不是 Explorer 框架窗口的忠实实现。

### 5.3 `desktop_host.cpp`

该模块实际上没有实现桌面图标宿主。

- 创建了一个名为 `Progman` 的全屏窗口；
- `InitializeDesktopIcons()` 只取得桌面 PIDL并注册变化通知；
- 没有创建 `SHELLDLL_DefView`、`SysListView32` 或等效视图；
- `m_hShellDefView` 和 `m_hSysListView` 始终为空；
- 注册的 `WM_USER + 100` 没有进入窗口过程；
- `HandleShellChangeNotify()` 只有声明；
- 右键菜单只是硬编码文本，命令没有处理，也没有调用 Shell Context Menu；
- 没有 `WorkerW`、多显示器、DPI、虚拟桌面或壁纸合成管理。

这不是桌面实现，只是一个使用 `Progman` 类名的顶层窗口加通知注册示例。

### 5.4 `taskbar_host.cpp`

该模块与真实任务栏的差距最大：

- 固定使用主屏幕和 48 像素高度；
- 没有 AppBar 注册、工作区协商、自动隐藏、多显示器或 DPI 逻辑；
- 没有创建开始按钮、任务列表和通知区域；
- `m_hStartButton`、`m_hTaskSwWindow`、`m_hNotificationArea` 始终为空；
- Shell Hook 虽被注册，但 `HandleShellHookMessage()` 直接返回 0；
- `HandleTrayNotification()` 只有声明且从未调用；
- `WM_COPYDATA` 载荷没有解析，只检查一个硬编码 magic；
- 广播 `TaskbarCreated` 是真实惯例，但单独这一行为不能构成任务栏实现。

真实二进制中可以提取到大量内部源文件路径，仅 `pcshell\shell\explorer` 路径就至少有 98 条，其中包括：

- `taskbar.cpp`、`tray.cpp`、`traynot.cpp`；
- `startmnu.cpp`、`clockbutton.cpp`、`searchbutton.cpp`；
- `taskband2\taskband2.cpp`、`tasklistwnd.cpp`、`taskbtngrp.cpp`；
- `taskband2\thumbnail.cpp`、`iconloader.cpp`、`secondarytray.cpp`；
- 多种通知中心、托盘溢出、辅助功能和遥测模块。

这直接说明，当前单一的 `taskbar_host.cpp` 只是对真实任务栏体系的极度压缩示意。

### 5.5 `shell_integration.h`

该文件不是“Shell COM 接口绑定实现”，只是一个待实现接口清单。

合理的公开 API 实现方向可能包括：

- `CoInitializeEx` / `CoUninitialize`；
- `SHParseDisplayName` 或 `ILCreateFromPath`；
- `ILFree`；
- `SHGetNameFromIDList`；
- `SHOpenFolderAndSelectItems`；
- `SHBindToObject`；
- `FindWindowW(L"Shell_TrayWnd", ...)`。

但这些只能构成自定义 Shell 原型的辅助层，不能据此声称与 Explorer 私有 IPC 协议一致。

## 6. 与真实二进制的交叉验证

### 6.1 得到验证的部分

- `pe_structure.json` 中 8 个段的名称、RVA、虚拟大小和原始大小与 `dumpbin /headers` 结果逐项一致；
- JSON 记录 136 个导入 DLL、约 1066 个命名导入符号，规模合理；
- 目标二进制包含 `Progman`、`Shell_TrayWnd`、`TrayNotifyWnd`、`CabinetWClass`、`SHELLHOOK`、`TaskbarCreated` 等字符串；
- 目标二进制包含 `/FACTORY`、`/ROOT`、`/SELECT`、`/SEPARATE`；
- PE 调试目录确实只记录 `explorer.pdb` 名称及 RSDS 标识。

### 6.2 没有得到验证的部分

- 没有证据表明重构类名 `CDesktopWnd`、`CTaskBand`、`CExplorerFrame` 与目标 PDB 类型一一对应；
- 没有函数地址、基本块、交叉引用或反编译代码与这些 `.cpp` 文件建立映射；
- 文档所称“PDB 符号结构映射”没有随项目提供任何符号导出、PDB 文件或映射表；
- 一些文档列出的 API 并非目标文件的同名静态导入，可能来自转发、序号、动态解析，也可能只是作者推测；
- `pe_structure.json` 没有记录文件版本、SHA-256、RSDS GUID 或生成工具，不能单独证明它对应哪一个 Explorer 版本。

### 6.3 入口点事实

IDA 已完成入口链反编译，调用关系为：

```text
start @ 0x1400A2940（18 字节）
  -> _security_init_cookie
  -> __scrt_common_main_seh @ 0x1400A27C0（369 字节）
       -> CRT/TLS 初始化
       -> WinMain @ 0x140023350（3764 字节）
```

`WinMain` 是 IDA 数据库已识别并命名的函数，不是本报告根据行为临时猜出的名称。IDA 为其识别出 168 个直接调用，反编译文本约 13.7 KB。重构代码虽然同样有 WinMain 形态，但并没有恢复这条真实初始化链及其业务规模。

### 6.4 真实 Shell 宿主主路径

`WinMain @ 0x140023350` 中可以直接确认以下调用：

| 调用点 | 目标 | 作用 |
|---|---|---|
| `0x140023B0C` | `ShellDDEInit(1)`，Shell32 ordinal 188 | 启用 Shell DDE |
| `0x140023B5D` | `OleInitialize(NULL)` | 初始化 OLE |
| `0x140023D2C` | `SetWinEventHook` | 安装 WinEvent hook |
| `0x140023DD7` | `sub_140087568` | 条件性创建桌面对象 |
| `0x140023F95` | `SHDesktopMessageLoop`，Shell32 ordinal 201 | 进入专用桌面消息循环 |
| `0x140024046` | `OleUninitialize` | 清理 OLE |
| `0x140024066` | `ShellDDEInit(0)` | 关闭 Shell DDE |

其中 `sub_140087568 @ 0x140087568` 是 183 字节的条件包装函数，在 `0x1400875CD` 调用 `SHCreateDesktop`（Shell32 ordinal 200），返回的桌面对象随后被传给 `SHDesktopMessageLoop`。因此，目标版本的主路径是“Explorer 编排 + Shell32 私有桌面对象/消息循环”，不是 `desktop_host.cpp` 手工注册一个 `Progman` 窗口后由通用消息循环维持。

真实 `WinMain` 还调用 `GetCommandLineW`、`PathGetArgsW` 和内部解析器。它本身没有调用 `CommandLineToArgvW`；后者在整个二进制中虽有 3 个交叉引用，却不属于该主解析路径。这与重构代码 `main.cpp:33` 的实现不同。

### 6.5 真实 TaskBand 初始化与清理

IDA 将 `sub_14002CB3C @ 0x14002CB3C` 反编译为 1305 字节、73 个直接调用的函数。其内部证据包括：

- Trace 名称为 `TaskBandInit`；
- 错误记录嵌入路径为 `pcshell\\shell\\explorer\\taskband2\\taskband2.cpp`；
- 创建/取得多个 COM 对象并执行 `IUnknown_SetSite`；
- 为实际任务栏窗口注册 `IDropTarget`；
- 注册 `HardError`、`TaskbarButtonCreated`、`SHELLHOOK` 和 `SysFrostedWindow` 消息；
- 在 `0x14002CEEE` 调用 Shell32 私有 `RegisterShellHook(hwnd, 3)`；
- 调用另外多个内部初始化函数，而不是只创建一个固定高度窗口。

与之成对的 `sub_1402ABD4C @ 0x1402ABD4C` 是 1063 字节的清理路径。它会释放多个 COM 成员、两次调用 `SHChangeNotifyDeregister`、调用 `RegisterShellHook(hwnd, 0)`、关闭主题句柄、`RevokeDragDrop`，最后执行 `IUnknown_SetSite(..., NULL)`。

这组初始化/清理对比 `taskbar_host.cpp` 的证据尤其明确：重构文件使用公开的 `RegisterShellHookWindow`/`DeregisterShellHookWindow`，真实目标则静态导入并调用 Shell32 ordinal 181 `RegisterShellHook`，且模式参数分别为 3 和 0。二者只是目标相似，并非同一实现的反编译还原。

此外，目标文件具有：

- `CreateWindowInBand` 的 10 个交叉引用；
- `CoCreateInstance` 的 188 个交叉引用；
- `DwmRegisterThumbnail` 的实际调用（`0x140346926`）；
- `SHChangeNotifyRegister` 和 `SHChangeNotifyDeregister` 各 5 处调用。

这些都说明真实 Explorer 是由大量窗口层级、COM 服务和任务栏预览/通知组件共同构成；重构文件没有对应结构。

### 6.6 命令参数和窗口类字符串交叉引用

第二轮脚本绕过 IDA 默认字符串列表，直接扫描 UTF-16LE 数据并获得了实际交叉引用：

| 字符串 | 地址 | 代码交叉引用 |
|---|---|---|
| `/FACTORY` | `0x1403A6068` | `sub_140006918 + 0x152` |
| `/ROOT` | `0x1403A60B8` | `sub_140006918 + 0xD2` |
| `/SELECT` | `0x1403A60A8` | `sub_140006918 + 0xF2` |
| `/SEPARATE` | `0x1403A6080` | `sub_140006918 + 0x132` |
| `Shell_TrayWnd` | `0x1403A7878` | 15 个直接代码交叉引用 |
| `Progman` | `0x1403B0698` | `sub_1400AA950 + 0x08` |
| `CabinetWClass` | `0x1403ADB78` | 1 个代码引用及多项数据表引用 |
| `TaskbarCreated` | `0x1403A5FC8` | 2 个直接交叉引用 |
| `SHELLHOOK` | `0x1403A6F98` | 2 个直接交叉引用 |
| `TrayNotifyWnd` | `0x1403AABA8` | `sub_140085064` 中 2 个引用 |

四个核心参数集中引用于同一个 547 字节解析函数 `sub_140006918 @ 0x140006918`。这证明真实解析器确实处理四者，也反证重构文件只实现 `/separate` 和 `/select,`、却在说明中声称支持 `/root` 与 `/factory` 的做法并不完整。

## 7. 可靠性分级

| 用途 | 评级 | 说明 |
|---|---|---|
| 解释 Explorer 的外部角色 | 中 | 能表达桌面、任务栏和文件夹窗口三类角色 |
| 学习少量 Win32/Shell API | 中低 | API 名称真实，但存在多处错误和不完整用法 |
| 编译为演示程序 | 低 | 当前无法通过语法检查和链接 |
| 替代系统 Shell | 极低 | 缺少绝大多数功能，并可能占用系统窗口类名 |
| 代表微软 Explorer 源码 | 不成立 | 无源码、符号或反编译映射证据 |
| `pe_structure.json` 的基础元数据 | 较高 | 段表已与指定本机二进制核对，但溯源字段不足 |

## 8. IDA 验证状态与证据文件

本轮已经完成入口链、真实 `WinMain`、四个核心参数字符串、桌面创建、专用消息循环和 TaskBand Shell Hook 生命周期的验证。证据文件为：

- `ida_evidence_19041_4522.json`：全局函数、段、导入和基础入口证据；
- `ida_deep_evidence_19041_4522.json`：关键函数伪代码、调用者、直接调用、重要导入交叉引用及 UTF-16 字符串交叉引用；
- `ida_extract_explorer_evidence.py` 与 `ida_extract_explorer_deep.py`：可重复执行的提取脚本。

### 地址—证据—谨慎命名表

| 地址 | 硬证据 | 可采用的描述 |
|---|---|---|
| `0x140023350` | IDA/PDB 名称 `WinMain` | 真实 Explorer 主入口 |
| `0x140087568` | 唯一调用 `SHCreateDesktop` 的包装函数 | 桌面对象创建包装器 |
| `0x14002CB3C` | `TaskBandInit` trace、`taskband2.cpp` 路径、注册 hook/drag-drop/site | TaskBand 初始化函数（高置信推断） |
| `0x1402ABD4C` | 注销通知/hook、释放 COM、撤销 drag-drop/site | TaskBand 清理函数（高置信推断） |
| `0x140006918` | 同时引用四个核心命令参数 | Explorer 内部命令行参数解析函数 |

“TaskBand 初始化/清理”仍是依据行为和内部诊断字符串作出的高置信命名，不应伪装成已恢复的微软原始函数名。

### 最终判定

即使把 `explorer_src` 当前五处编译错误全部修复并补齐九个辅助函数，它仍然只会成为一个自定义 Shell/文件浏览器原型。它没有恢复目标二进制的私有 Shell32 桌面契约、真实 TaskBand 对象体系、COM 服务图、Shell IPC、窗口 band、托盘/缩略图子系统或实际初始化顺序。

因此不应把该目录改名或描述为“Explorer 完整重构源码”“微软 Explorer 源码”或“与 19041.4522 等价的反编译源码”。较准确的名称是：**基于公开 Win32/Shell API 编写的 Explorer 概念原型，并附带部分真实 PE 元数据**。
