# 核心关联逻辑分析

数据源：`ida_core_logic_round4_19041_4522.json`。21 个指定目标全部解析并成功生成 Hex-Rays 伪代码。

## 1. 进程模式分派

`sub_1400AA63C @ 0x1400AA63C` 返回的 mode 已恢复为：

| 值 | 触发条件 | 后续行为 | 分析名称 |
|---:|---|---|---|
| 2 | 默认；不是 Shell host，且没有 `/FACTORY` GUID | 解析 PIDL/路径并路由普通文件夹请求 | `NormalFolderInvocation` |
| 3 | Shell 启动标志成立；取得 `Local\ExplorerIsShellMutex` 后仍不存在 `Progman`/`Proxy Desktop` | 初始化桌面、TaskBand/Tray 并进入 `SHDesktopMessageLoop` | `ShellHost` |
| 4 | `/FACTORY` 后存在任意非空 GUID | 运行普通 COM LocalServer factory 路径 | `ComFactory` |
| 5 | 请求 Shell host，但已存在 `Progman`/`Proxy Desktop`，或满足 `IsOS(0x1E)` | 通过 `OpenNewWindow` 打开 `shell:::{52205FD8-5DFB-447D-801A-D0B52F2E83E1}` | `OpenDefaultExplorerWindow` |
| 6 | `/FACTORY,{5BD95610-9434-43C2-886C-57852CC8A120}` | 控制面板 Explorer host factory 路径 | `ControlPanelExplorerHostFactory` |

本机注册表直接确认 mode 6 GUID：

```text
HKCR\CLSID\{5BD95610-9434-43C2-886C-57852CC8A120}
  (Default) = CLSID_ControlPanelProcessExplorerHost
  LocalServer32 = %SystemRoot%\explorer.exe /factory,{5BD95610-9434-43C2-886C-57852CC8A120}
```

## 2. 参数切分规则

`sub_140006B44 @ 0x140006B44` 不是 `CommandLineToArgvW` 包装器，而是 Explorer 自己的逗号/等号参数切分器：

- 以逗号 `,` 或等号 `=` 分隔；
- 双引号内的逗号/等号不作为分隔符；
- `""` 在引号内部转义为一个字面双引号；
- 自动移除字段首尾的空白控制字符；
- 支持按字段序号提取；
- 输出缓冲区不足时截断并保证 NUL 结尾。

这解释了 `/select,<path>`、`/factory,<guid>` 和 `/root,<arg>` 的真实语法。现有 `explorer_src` 直接使用 `CommandLineToArgvW`，无法等价表达这套规则。

## 3. PIDL 与 `/ROOT` 路径

`/IDLIST` 不只是普通文本参数。`sub_140234B30` 会：

```text
sub_140234A70(commandLine, index, &sharedHandleOrAddress, &size)
  -> sub_140234B6C(sharedHandleOrAddress, size)
      -> 返回新 PIDL
```

这是一条跨进程/共享内存 PIDL 传递链。`/ROOT` 的特殊展开由 `sub_1402349D8` 调用内部 Shell 解析服务完成，而不是简单的路径拼接。

## 4. COM apartment 初始化

`sub_140025F44 @ 0x140025F44` 的确切策略：

```text
CoInitializeEx(NULL, 6)  // STA | DISABLE_OLE1DDE
  S_FALSE -> 归一化为 S_OK
  RPC_E_CHANGED_MODE -> CoInitializeEx(NULL, 4) // MTA | DISABLE_OLE1DDE
      S_FALSE -> S_OK
      RPC_E_CHANGED_MODE -> 返回 S_FALSE
```

这比简化代码一次调用 `InitializeExplorerCOM` 更具体，也解释了真实 `WinMain` 中按返回状态决定是否 `CoUninitialize` 的逻辑。

## 5. Shell 窗口对象桥接

`sub_14007DD80 @ 0x14007DD80` 是 `Shell_TrayWnd`、`TrayNotifyWnd`、`TrayInputIndicatorWClass` 等多个类共用的 WndProc。它不直接处理任务栏消息，而是把 Win32 消息转发给 C++ 对象：

```text
WM_NCCREATE
  -> CREATESTRUCT::lpCreateParams 取得对象
  -> object->hwnd = hwnd
  -> SetWindowLongPtr(hwnd, offset 0, object)
  -> object virtual WindowMessage(...)

其他消息
  -> GetWindowLongPtr(hwnd, 0)
  -> 临时 AddRef
  -> object virtual WindowMessage(...)
  -> WM_NCDESTROY 时清空 HWND 与窗口额外数据
  -> Release
```

`TrayShowDesktopButtonWClass` 使用 `sub_1400806C0`，结构相同，但消息接口嵌入在对象 `+0x18`，HWND 位于 `+0x20`。

因此真正的消息处理逻辑分散在对象虚函数中；仅查看注册窗口类的函数会误以为实现很简单。

## 6. TaskBand 两阶段初始化

第一阶段 `sub_14002CB3C`：

- 创建 task list 和 TaskBand 对象；
- 建立 `IUnknown_SetSite` 关系；
- 注册拖放；
- 创建 Shell hook service；
- `RegisterShellHook(hwnd, 3)`；
- 注册窗口消息并恢复绘制。

第二阶段 `sub_14002BF38`，trace 名为 `TaskBandDelayedInit`：

- 启动受 feature flag 控制的 Shell/沉浸式组件；
- 创建 icon container，并调用 Shell32 #906；
- `EnumWindows(sub_140060830, self)` 回填已存在任务窗口；
- 连接对象偏移 `+400..+440` 的六类可选服务；
- 初始化 secondary taskbar、通知和 UI 子系统；
- 注册两组 Shell change notifications；
- 创建并启动偏移 `+696` 的服务对象；
- 应用最终 TaskBand 状态。

通知注册的直接参数：

```text
registration A:
  sources = 0x8002
  events  = 0x0C008000
  message = 0x43A
  pidl    = NULL

registration B:
  sources = 0x8002
  events  = 0x2000
  message = 0x43A
  pidl    = SHGetKnownFolderIDList(private KFID, flags 0x4000)
```

清理函数 `sub_1402ABD4C` 会注销这两个 registration，并按相反顺序断开 Shell Hook、drop target、site 和 COM 成员。

## 7. TaskBand 设置变化传播

`sub_140033100` 显示设置变化不是简单重画：

1. 向 TaskBand 私有接口发送 operation 26；
2. `WindowMetrics` 变化时同步重算或向主任务栏投递消息 `0x433`；
3. 根据设置映射更新 TaskBand feature 状态；
4. `SettingsCacheChangeMessage` 触发缓存状态比较和 UI 切换；
5. 视觉相关设置会依次刷新按钮、分组和主题。

## 8. Window band 与缩略图

第四轮确认：

- `TaskbarIconicApp` 使用 band 8；
- `AltTabThumbnailWnd` 使用 band 6；
- 多种任务栏 tooltip 使用 band 16；
- `Worker Window` 是另一类隐藏 Shell 工作窗口；
- TaskBand 私有 thumbnail 使用 `DwmpRegisterThumbnail(destination, source, 0, 1, out)`，随后设置 `DWM_TNP_SOURCECLIENTAREAONLY`，并在可用时附加 source rectangle。

`TaskbarIconicApp` 创建后还会设置 DWM attribute 7 和 13、绑定来源应用身份属性，并以 `SW_SHOWNA` 显示。它不是普通不可见占位窗口，而是任务栏/DWM 代理链的一部分。

## 9. Tray host 初始化入口

`sub_140087628` 通过 `SHCreateThread(worker, singleton, 0x282A, callback)` 启动桌面/任务栏线程。初始化回调 `sub_14002C5B0` 只有 5 字节，直接尾跳至 `TrayInit @ 0x14002C5BC`。根据 `SHCreateThread` 的公开契约，这个 callback 会在新线程中先于 worker 执行，而且创建线程的一方会等待 callback 返回。因此 `TrayInit` 是同步初始化屏障，不是 worker 结束后的完成通知。

`TrayInit` 已确认执行：

- 设置对象偏移 `+616` 的初始化中标志；
- 初始化偏移 `+296` 的临界区；
- 把对象内嵌的 message-filter 接口注册给 `CoRegisterMessageFilter`，保存旧 filter 至 `+544`；
- 调用 `SetProcessInformation(process, 8, &one, 8)`；
- 调用 startup coordinator 虚函数 `+0x60`；
- 调用 USER32 ordinal 2611，参数固定为 `(11, 0, 1000)`；
- 通过 `sub_14002E1F8` 创建主 `Shell_TrayWnd`；
- 创建一个内部 COM 服务，并用对象 `+32` 的内嵌接口连接它；
- 对主任务栏 HWND 注册电源设置通知，句柄保存至 `+560`；
- 调用 startup coordinator 虚函数 `+0x68`；
- feature 条件允许时进入 `sub_14002D5F8` 完成后续 Tray/TaskBand 初始化。

`0x282A` 可分解为 `CTF_THREAD_REF | CTF_COINIT_STA | CTF_REF_COUNTED | CTF_OLEINITIALIZE | CTF_NOADDREFLIB`。随后 `pfnThreadProc @ 0x14007A880` 启用线程级 Shell change notification，运行 Tray 服务/消息循环，退出时注销六个 COM class object、恢复旧 message filter。

第五轮也修正了一个结构判断：`0x1404348C8` 并非独立的 `SHCreateDesktop` 参数表，而是以 `0x140434820` 为基址的 Tray 全局单例内部偏移 `+0xA8`。Shell32 #200 接收的是这个嵌入式子对象/接口；其确切接口类型仍待虚表恢复。

## 10. `/IDLIST` 的精确传输格式

`sub_140234A70` 要求 `/IDLIST` 后一字段满足：

```text
:<decimal shared-block handle>:<decimal owner process id>
```

首字符必须是冒号；两个字段均由 `StrToIntW` 按十进制读取。消费链为 `SHCORE #184 -> ILClone -> SHCORE #186`，而 `WinMain` 结束时 `sub_140234BC4` 再次扫描所有 `/IDLIST`，以 `SHCORE #187(handle, pid)` 释放共享块。

## 11. 已存在任务窗口回填

`EnumWindows(sub_140060830, TaskBand)` 对每个顶层窗口执行：

- 排除 ghost window，并读取 window band；
- 根据内部 band 接受表筛选；
- USER32 #2574 判定 Shell/immersive-managed window；带有 `Microsoft.Windows.ShellManagedWindowAsNormalWindow` 属性时可按普通窗口处理；
- 要求内部过滤通过且窗口可见；
- 有 owner 的窗口只有设置 `WS_EX_APPWINDOW` 才保留；
- 排除 `WS_EX_TOOLWINDOW`；
- 通过后由 `sub_140061250` 查找或创建 TaskBand COM 对象，再由 `sub_14004DF2C` 修正 owner/owned-window 关系。

## 12. Tray 单例构造入口

第六轮对 `0x140434820..0x140434C1F` 扫描得到 159 个字段交叉引用、103 个引用函数，111 个选定函数全部成功反编译。扫描范围末端已经进入相邻全局变量，因此高置信 Tray 对象边界目前是至少 `+0x328`，而不是整个 0x400 扫描区。

关键构造入口是：

```text
sub_1400A20DC()
  -> sub_140015BCC(&unk_140434820)
  -> return &unk_140434820
```

大量外围组件通过 `sub_14003C5A0(&unk_140434820, outService, flag)` 查询 Tray/Shell 服务，包括 Action Center、Control Center、App Saver 和其他任务栏组件。`SHCreateDesktop` 接收地址 `0x1404348C8`，恰好等于 Tray 单例 `+0xA8`，所以它是嵌入接口而不是独立参数块。

第六轮导出的 `off_14036CB18/38/58/78` 相距 0x20，是同一个 104 字节 TaskWindow record 的四个短接口虚表，每个表只有四个槽；连续读取 40 个槽会跨入后续相邻虚表，不能把整段误认为一个大型接口表。

## 13. Tray 对象布局与九个嵌入接口

`sub_140015BCC` 的 574 字节构造体初始化已完整恢复。对象至少延伸至 `+0x320`，最后一次写入为 `*(QWORD*)(self+0x320)=0`，因此最小尺寸为 `0x328`。

构造函数直接写入以下虚表：

| 对象偏移 | 虚表地址 | 当前分析角色 |
|---:|---:|---|
| `+0x00` | `0x140374200` | 主对象；由公共 `Shell_TrayWnd` WndProc 使用 |
| `+0x10` | `0x140374180` | 嵌入接口 |
| `+0x18` | `0x140374150` | `CoRegisterMessageFilter` 使用的接口 |
| `+0x20` | `0x1403741D8` | 传给内部 Tray COM service 的 site 接口 |
| `+0x28` | `0x1403741B8` | 嵌入接口 |
| `+0x30` | `0x140374110` | 嵌入接口 |
| `+0x38` | `0x140373FE0` | 38 槽的大型 Tray/Shell 服务接口 |
| `+0x40` | `0x140374130` | 嵌入接口 |
| `+0xA8` | `0x140373FA8` | 传给 `SHCreateDesktop` 的接口；`+0xB0` 回指主对象 |

此外构造函数在 `+0x1BC` 初始化响应监控参数，默认值包括 8、200、5000、10000、2、250，并允许注册表 `...Diagnostics\Performance\Shell\ResponseMonitor` 的 `MinTriggerPeriod`、`LatencyThreshold`、`LatencyPeak`、`LatencyAverageWeight`、`LatencyWeigthBoost`、`IdleThreshold` 覆盖其中部分值。

`sub_14003C5A0` 是高频 Tray service getter：只有状态字节 `+441` 成立时才工作；根据 `+440` 与调用参数决定缓存 COM 对象到 `+504`，或为本次调用临时创建。使用的 `CLSCTX` 固定为 `0x404`。

## 14. 主任务栏虚表与实际 WndProc

第八轮解析 9 张表、84 个唯一方法，84 个全部反编译成功。主表 `0x140374200` 的有效核心布局为：

| 槽 | 地址 | 行为 |
|---:|---:|---|
| 0 | `0x14009C360` | 返回常量 2；全局单例式 AddRef |
| 1 | `0x14009C380` | 返回常量 1；全局单例式 Release |
| 2 | `0x1400646E0` | 4168 字节的真实 `Shell_TrayWnd` 消息处理器 |

`sub_1400646E0` 直接处理 `WM_CREATE`、`WM_DESTROY`、`WM_QUERYENDSESSION`、`WM_ENDSESSION`、`WM_SETCURSOR`、`WM_COPYDATA`、`WM_COMMAND`、`WM_SYSCOMMAND/SC_CLOSE`、`WM_TIMER`、`WM_POWERBROADCAST`、`WM_WTSSESSION_CHANGE`、`WM_HOTKEY`、`WM_NCDESTROY` 以及大量 `0x4E5..0x5CC` 私有消息。未直接命中的消息先交给对象 `+800` 的 coordinator 虚方法；该服务未处理时才调用 `DefWindowProcW`。

主要定时器已经可见：`0x10/0x11` 刷新 Tray、`0x12` 更新状态、`0x13` 完成窗口切换、`0x15` 检查磁盘空间、`0x17` 检查 staging area、`0x18` 执行 `CoFreeUnusedLibraries/RtlFlushHeaps`、`0x1B` 更新 retail-demo/OOBE 状态、`0x1C` 处理输入/任务栏模式切换。

## 15. `SHCreateDesktop` 的七槽桥接接口

Tray `+0xA8` 虚表 `0x140373FA8` 的全部行为：

1. 清空输出并返回 `E_NOTIMPL`；
2. 返回常量 2；
3. 返回常量 1；
4. 查询 Tray coordinator `+800` 的布尔状态；
5. 返回 `Shell_TrayWnd` HWND；
6. 保存 Shell32 创建/提供的桌面 HWND 到进程全局；
7. 接收桌面关闭/失败状态，必要时记录强制退出码并通知 Explorer shutdown 状态。

这证明 Shell32 #200 与 Explorer Tray 之间不是单纯传入配置结构，而是双向桌面生命周期桥接：Shell32 可以取得任务栏 HWND、回传桌面 HWND、查询协调器状态并报告桌面关闭结果。

Tray `+0x20` 接口会监控 PIDL 变化：当类型为 1 或 4，且目标扩展名是 `.LNK`/`.URL` 时克隆 PIDL，并向主任务栏投递私有消息 `0x4E5`；主 WndProc 消费后负责释放两个 PIDL。另一个方法向主任务栏投递 `0x4E6`。

## 16. Round 9 最终契约

16 个最终消息辅助函数全部成功反编译。`WM_CREATE` 会保存全局主 Tray HWND、初始化 AudioHID、注册 `Logoff User` 消息并启动 coordinator；`WM_DESTROY` 反向移除 DPI/monitor 属性、注销 500..589 热键、注销 Shell change notification、释放内部服务、关闭 AudioHID、销毁临界区并两次确保投递 `WM_QUIT`。

私有消息 `0x4EE` 进一步确认 SHCORE #184/#186/#187 是通用共享块 IPC 契约：消息参数就是 shared handle 与 owner PID；锁定后的块传给对象 `+160` 的消费者，随后无条件 unlock/free。

Tray QITAB 映射：

| 对象偏移 | IID | 本机注册表名称 |
|---:|---|---|
| `+0x10` | `{6D67E846-5B9C-4DB8-9CBC-DDE12F4254F1}` | `ITrayDeskBand` |
| `+0x28` | `{8EC4FC3A-DDB1-4E84-A7FC-210EC0FFEE84}` | `IImmersiveSystemModeNotification` |
| `+0x30` | `{22BA7CC0-8E75-484F-844E-0B6D74105413}` | `IGlobalRudeWindowNotifications` |
| `+0x38` | `{70411B5B-40AB-4D72-BA40-CE300C4EBCD4}` | 未公开名称 |
| `+0x40` | `{ED06FB14-F5D5-4395-BE18-8041900A9B1D}` | 未公开名称 |
