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
