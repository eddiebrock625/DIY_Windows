# 未公开 API 调用分析

数据源：`ida_private_api_logic_19041_4522.json`，共收集 203 个候选导入和 451 个相关函数记录；173 个函数成功生成伪代码。Hex-Rays 仅对 `sub_140241414 @ 0x140241414` 返回空 cfunc，该函数不在 Explorer 主入口、桌面或 TaskBand 主链上。

原始 JSON 对一个 `call [IAT]` 可能同时记录 code/data 两种 xref；本报告的调用次数均按 `xref_from` 地址去重。

## 1. Shell 宿主核心私有接口

| 模块/序号 | IAT | 唯一调用点 | 分析结论 | 置信度 |
|---|---:|---|---|---|
| Shell32 #181 `RegisterShellHook` | `0x14039E060` | `0x14002CEEE`, `0x1402AC094` | TaskBand 以 mode 3 注册、以 mode 0 注销 | FACT |
| Shell32 #188 `ShellDDEInit` | `0x14039E170` | `0x140023B0C`, `0x140024066` | `WinMain` 进入/离开 Shell host 时成对调用 | FACT |
| Shell32 #200 `SHCreateDesktop` | `0x14039E190` | `0x1400875CD` | 创建不透明桌面对象 | FACT |
| Shell32 #201 `SHDesktopMessageLoop` | `0x14039E168` | `0x140023F95` | 运行桌面专用消息循环 | FACT |
| Shell32 #899 | `0x14039E178` | `0x140023693` | 接收 Explorer process mode，失败位置记录为 `initcab.cpp:1312` | HIGH |
| Shell32 #906 | `0x14039E018` | `0x14002B987` | TaskBand icon container 建立后调用，随后设置线程标志 | MEDIUM |

这条链表明 Explorer 本体主要负责编排；桌面创建和消息循环核心契约位于 Shell32 私有导出中。

## 2. TaskBand 图标和 Shell Item 接口

| 序号 | 调用点 | 可确认行为 | 当前分析别名 | 置信度 |
|---:|---:|---|---|---|
| Shell32 #790 | `0x1401EF2DD`, `0x1402F11F4` | 输入父 `IShellFolder` 与 child PIDL，输出系统图像列表索引 | `AnalystMapPidlToImageIndex` | HIGH |
| Shell32 #792 | `0x14004F13A` | 接收含回调的异步请求结构，完成图标索引获取 | `AnalystMapPidlToImageIndexAsync` | HIGH |
| Shell32 #850 | `0x14005F303`, `0x14034120B` | 比较两个文件系统路径；返回值 2 被当作相同对象 | `AnalystCompareFileSystemPaths` | HIGH |
| Shell32 #895 | `0x140025B84` | 输入 `IShellItem*`，向 260 字符缓冲区写路径/解析名 | `AnalystGetShellItemPath` | HIGH |
| Shell32 #907 | `0x1402F053F` | 解析间接图标位置，更新路径/资源索引，并可能返回分配的 PIDL | `AnalystResolveIndirectIconSpec` | MEDIUM |

内部源路径进一步把这些调用定位到：

- `pcshell\shell\explorer\taskband2\taskband2.cpp`；
- `pcshell\shell\explorer\taskband2\iconcontainer.cpp`；
- `pcshell\shell\windows.ui.shell\broker\tileiconloader\lib\tileiconloader.cpp`。

## 3. COM/对象激活类接口

| 序号 | 调用点 | 可确认行为 | 置信度 |
|---:|---:|---|---|
| Shell32 #764 | `0x14029DB55` | 三参数调用：CLSID-like、IID、`void**`；返回对象随后按 COM vtable 使用 | MEDIUM |
| Shell32 #866 | `0x14029E15D` | 使用从注册表 `OpenWithLauncher` 解析出的 GUID 激活对象 | MEDIUM |
| Shell32 #894 | `0x1402A4DC4` | 输入 Shell 对象、owner HWND、PIDL、操作码/flag，执行项目路由/打开动作 | LOW–MEDIUM |
| Shell32 #885 | `0x140098F40` | 与 `_fCanRegisterWithShellService` 事件共同参与 Shell service 注册 | MEDIUM |

SHCORE #200 有 5 个调用点。`sub_140006898` 和 `sub_14029E0B0` 明确显示它把宽字符串转换成 16 字节 GUID，因此可高置信标记为 GUID 文本解析接口，但官方内部名称仍未知。

SHCORE #184/#186/#187 则构成明确的共享块生命周期：

```text
#184(sharedHandle, ownerPid) -> locked address
  -> ILClone(PIDL)
#186(locked address)         -> unlock
...
#187(sharedHandle, ownerPid) -> release transferred block
```

该链被 `/IDLIST` 参数解析和清理函数直接使用，可分别标为 `AnalystLockSharedBlock`、`AnalystUnlockSharedBlock`、`AnalystFreeSharedBlock`，置信度为 HIGH。

## 4. Window band 私有契约

`api-ms-win-rtcore-ntuser-private-l1-1-0` 提供：

- `CreateWindowInBand`：10 个唯一调用点；
- `GetWindowBand`：22 个唯一调用点。

已恢复的窗口用途包括：

| 类名 | 调用函数/内部路径 | Band | 用途 |
|---|---|---:|---|
| `AltTabThumbnailWnd` | `0x140346804` | 6 | Alt-Tab/任务栏缩略图承载窗口 |
| `tooltips_class32` | `0x140033C70`, `0x1400832A4`, `0x14011D25C` 等 | 16 | 任务栏按钮、开始按钮、feeds 等 tooltip |
| 动态类名 | `0x140092598` | 14 | Shell 后台/辅助窗口 |
| `TaskbarIconicApp` | `0x1402AF630` | 需继续恢复 | 任务栏 iconic app 代理窗口 |
| `UserOOBEWindowClass` | `0x140367688` | 需继续恢复 | OOBE 覆盖窗口 |

`GetWindowBand` 大量用于 Shell Hook 过滤：band 1、8、16 被区别对待，用来避免将 Shell 自身、沉浸式或特殊层窗口作为普通任务按钮处理。这是简化源码完全没有的关键逻辑。

## 5. DWM 私有缩略图/实时预览接口

| API | 序号 | 唯一调用点数 | 作用 |
|---|---:|---:|---|
| `DwmpActivateLivePreview` | 113 | 9 | 启用/取消桌面或任务窗口 live preview |
| `DwmpQueryThumbnailType` | 114 | 1 | 查询 taskband thumbnail 类型 |
| `DwmpRegisterThumbnail` | 124 | 1 | 以扩展参数注册任务栏缩略图 |
| `DwmGetGraphicsStreamClient` | 139 | 9 | 获取 DWM graphics stream client |
| `DwmGetGraphicsStreamTransformHint` | 140 | 5 | 获取图形流变换提示 |
| `DwmGetTransportAttributes` | 141 | 4 | 查询 DWM transport 属性 |
| DwmApi #159 | 159 | 1 | 对窗口/矩形提交未命名 DWM 操作，语义待定 |

`sub_140346804` 的完整路径为：

```text
CreateWindowInBand("AltTabThumbnailWnd", band 6)
  -> DwmRegisterThumbnail
  -> DwmUpdateThumbnailProperties
  -> SetLayeredWindowAttributes 或 SetWindowCompositionAttribute(attribute 19)
  -> DwmSetWindowAttribute(attribute 13)
  -> SetPropW("NonRudeHWND")
  -> ShowWindow(SW_SHOWNOACTIVATE)
```

## 6. USER32/UxTheme/TWINAPI 等未命名序号

| 模块/序号 | 调用形态与推断 | 置信度 |
|---|---|---|
| USER32 #2521 | 本机导出表给出名称 `GetProcessUIContextInformation`; 输入 process handle 和输出结构 | FACT |
| USER32 #2574 | 11 个唯一调用点，输入 HWND；与 `GetWindowBand` 联用以识别特殊/沉浸式窗口 | HIGH（行为），LOW（官方名称） |
| USER32 #2573 | Shell Hook 事件过滤中输入 HWND | MEDIUM |
| USER32 #2005 | 对 IME、InputIndicator、TrayIndicator 子窗口调用 | MEDIUM |
| USER32 #2522 | 对 `CreateWindowInBand` 创建的隐藏辅助窗口调用 | LOW |
| USER32 #2611 | Taskbar 创建前调用 `(11, 0, 1000)` | LOW |
| UxTheme #126 | 复杂绘制接口，接收 HDC、部件、矩形和颜色/flag | MEDIUM |
| UxTheme #138 | 10 个唯一调用点，返回布尔值并影响 TaskBand light/composited 资源选择 | HIGH（行为），LOW（官方名称） |
| TWINAPI #9 | 用于决定是否查询沉浸式窗口/应用身份服务 | MEDIUM |
| DComp #1046 | 本机导出表显示转发到 `win32u.NtDCompositionGetFrameStatistics` | FACT |
| NInput #2506 | `WinMain` 传入 `-HorizontalScrollMode 2 -VerticalScrollMode 2` | HIGH（行为） |
| AppResolver #1 | Explorer shutdown 路径调用 `(NULL, NULL, 1)` | MEDIUM |

## 7. 尚不能安全命名的接口

以下接口已获得调用点和伪代码，但仍应保留序号名称：

- Shell32 #896：清理 recent items 后以参数 `1281` 调用；
- Shell32 #894：七参数 Shell item 路由操作；
- USER32 #2005/#2522/#2573/#2574/#2611；
- UxTheme #126/#138；
- TWINAPI #9；
- DwmApi #159；
- 多个 SHCORE 序号，尤其 #190（34 个唯一调用点，可能承担 feature/config 查询族职责）。

在没有更多调用语义、私有 PDB 或目标 DLL 本体反编译支持前，不应给这些接口硬套官方名称。
