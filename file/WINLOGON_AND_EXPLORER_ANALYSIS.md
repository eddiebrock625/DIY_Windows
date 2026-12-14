# Windows explorer.exe 真实二进制逆向与微软内部源码树结构分析

## 1. 真实二进制取证说明 (Real Binary Forensics)

Windows 官方 `explorer.exe` (`C:\Windows\explorer.exe`) 为微软闭源 C++ 编译的可执行文件。
通过对目标二进制文件进行**字节级逆向扫描与 PE 断言日志 (Assertion & Trace) 提取**，直接从用户本地机器的 `explorer.exe` 中提取出了**微软内部官方源码仓库路径 (Internal Source Tree)、内部 C++ 类与模块分工**：

### 微软官方内部 C++ 源码文件列表 (部分提取自真实二进制断言):
* `pcshell\shell\explorer\initcab.cpp` — 资源管理器 Cabinet 框架与初始化入口
* `pcshell\shell\explorer\taskbar.cpp` — 任务栏主逻辑实现 (Taskbar Host)
* `pcshell\shell\explorer\tray.cpp` — 系统托盘与 Tray Window 管理
* `pcshell\shell\explorer\pearl.cpp` — Windows 开始按钮对象 (内部代号 Pearl)
* `pcshell\shell\explorer\taskband2\taskband2.cpp` — 现代任务栏 TaskBand2 容器
* `pcshell\shell\explorer\taskband2\tasklistwnd.cpp` — 任务栏窗口按钮列表视图
* `pcshell\shell\explorer\taskband2\shelliconloader.cpp` — 任务栏 Shell 图标异步加载器
* `pcshell\shell\explorer\taskband2\badgevisuals.cpp` — 任务栏角标 (Badge) 与通知绘制
* `pcshell\shell\explorer\traynotificationcenterbutton.cpp` — 通知中心按钮控制器
* `pcshell\shell\explorer\trayshowdesktop.cpp` — 显示桌面 (Show Desktop) 边缘响应
* `pcshell\shell\explorer\useridledetector.cpp` — 用户空闲检测与节能管理
* `pcshell\shell\explorer\prelaunchappmanager.cpp` — 应用程序预加载与 Prelaunch 优化

---

## 2. 真实 ETW/内部事件追踪机制

二进制数据中包含以下真实注册的界面与初始化追踪节点：
* `TrayInit_TrayWindowCreate`：任务栏窗口创建追踪
* `TrayInit_AppResolverCreate`：应用解析器初始化
* `TrayInit_SystemTrayManagerInit`：系统托盘管理者初始化
* `TrayInit_BeginLoadingNonShellIcons`：非 Shell 图标延迟加载
* `TrayInit_CreateFirstPartyIcons`：系统原生图标创建
* `TrayInit_CreateOverflow`：托盘溢出区域创建

完整真实的 100+ 个微软内部源文件清单与事件标识已写入 `explorer_src/real_binary_symbols.json`。


# Windows winlogon.exe 真实二进制逆向与微软内部源码树结构分析

## 1. 真实二进制取证说明 (Real Binary Forensics)

对 `C:\Windows\System32\winlogon.exe` 进行逆向取证分析，直接从目标二进制断言日志中提取出了微软官方 `winlogon` 内部源码路径：

### 微软官方内部 Source Tree (提取自 winlogon.exe 二进制):
* `clientcore\ds\security\umstartup\winlogon\core\logon.c` — 登录主状态机与凭据流转
* `clientcore\ds\security\umstartup\winlogon\core\globalstore.c` — 全局会话数据存储
* `clientcore\ds\security\umstartup\winlogon\core\userobj.c` — 用户 Token 与 Profile 对象
* `clientcore\ds\security\umstartup\winlogon\core\tracecollector.c` — 登录跟踪与 ETW 收集
* `onecore\ds\security\umstartup\candidateaccountmanagerpolicy\candidateaccountmanagerpolicy.cpp` — 账户策略管理
* `onecoreuap\internal\shell\inc\LogonTelemetryWinLogonHelpers.h` — 登录遥测辅助头文件

---

## 2. winlogon.exe 与 explorer.exe 真实二进制级别的关联机制

1. **注册表项硬编码**：`winlogon.exe` 中包含对 `Software\Microsoft\Windows NT\CurrentVersion\Winlogon` 的硬编码查询，调起 `Userinit` (userinit.exe) 和 `Shell` (explorer.exe)。
2. **桌面上下文**：二进制中显式绑定 `Winsta0\Winlogon` 和 `Winsta0\Default`，在 `CSession` 实例化后通过 `SwitchDesktop` 切换桌面。
3. **看门狗重启**：`winlogon.exe` 在拉起 `explorer.exe` 后，绑定进程 PID，通过 ETW `Wl_ShellReadyOrTimedOut` 监听就绪状态，并在崩溃时自动重启 Shell。
