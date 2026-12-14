# Explorer 10.0.19041.4522 静态重建

本目录不是微软原始源码，而是根据指定二进制和 IDA 伪代码编写的高置信静态重建。所有分析都绑定到以下目标：

- 文件：`C:\Windows\explorer.exe`
- 版本：`10.0.19041.4522`
- SHA-256：`988A56D897915315EEF9CA679B3BC8ADFCECF5E227AEA99AAA1817620520E97E`
- ImageBase：`0x140000000`

## 置信度标记

- `FACT`：导入表、地址、字符串交叉引用或反编译中直接可见；
- `HIGH`：由成对的初始化/清理、参数流和内部源路径共同支持；
- `MEDIUM`：行为明确，但原始类型或名称未知；
- `LOW`：仅作为占位假设，不能当作微软命名或正式原型。

所有 `Analyst*`、`Ordinal*` 名称都是分析用别名，不是恢复出的微软符号。

## 已确认的主关系

```text
start @ 0x1400A2940
  -> __scrt_common_main_seh @ 0x1400A27C0
      -> WinMain @ 0x140023350
          -> 内部模式解析 sub_1400AA63C
          -> Shell32 ordinal 899（按模式初始化 Explorer/Shell 环境）
          -> [mode == 3: Shell host]
              -> ShellDDEInit(1), ordinal 188
              -> OLE/COM 与大量内部服务初始化
              -> sub_140087568
                  -> SHCreateDesktop, ordinal 200
              -> TaskBand/Tray 初始化函数簇
              -> SHDesktopMessageLoop, ordinal 201
              -> TaskBand/Tray/COM 清理
              -> ShellDDEInit(0)
          -> [其他模式]
              -> sub_140006918（文件夹命令解析）
              -> COM broker/现有 Shell 路由/文件夹窗口打开
```

真实桌面由 Shell32 私有桌面对象与专用消息循环承载；真实任务栏则是 TaskBand、Tray、通知区、缩略图、window band 和多个 COM 服务组成的对象图。它们不能用一个 `Progman` 窗口或一个空 `Shell_TrayWnd` 类等价替代。

## 文件

- `explorer_19041_4522_reconstructed.cpp`：最终统一源码入口；
- `FINAL_ANALYSIS.md`：最终结论、证据、GUID/QITAB 与未公开 API 摘要；
- `private_api_contracts.h`：未公开 API 的地址、序号及推断原型；
- `private_import_inventory.csv`：203 个候选私有/序号导入的完整 IAT、唯一调用点和调用函数清单；
- `CORE_LOGIC_ANALYSIS.md`：进程模式、参数切分、PIDL、窗口转发和两阶段 TaskBand 初始化；
- `command_line_reconstructed.cpp`：真实文件夹命令解析逻辑；
- `shell_host_reconstructed.cpp`：入口和 Shell 宿主生命周期；
- `taskband_reconstructed.cpp`：TaskBand 初始化/清理配对逻辑；
- `tray_host_reconstructed.cpp`：`TrayInit`、主任务栏窗口创建前后阶段及其 COM/电源通知关系；
- `tray_interfaces_reconstructed.cpp`：九个嵌入接口中的桌面桥接接口与主 `Shell_TrayWnd` 消息分派；
- `tray_lifecycle_reconstructed.cpp`：主任务栏创建/销毁和共享块私有消息；
- `task_window_reconstructed.cpp`：TaskBand 对顶层窗口的 band/style 筛选、对象创建和已存在窗口回填；
- `tray_thumbnail_reconstructed.cpp`：任务栏窗口、通知区和 DWM 缩略图逻辑。
- `window_dispatch_reconstructed.cpp`：Shell 窗口对象与 Win32 WndProc 的公共桥接逻辑。

## 当前边界

已经可以恢复控制流和 API 契约，但仍不能恢复：

- 原始 C++ 类名、头文件和局部变量名；
- 私有 COM IID/CLSID 的语义名称；
- 被优化、内联或合并的源码边界；
- 未包含在公开 PDB 中的函数名；
- Shell32/SHCORE 非名称序号导出的官方内部名称。

因此这些文件用于逆向分析、调用关系验证和后续类型恢复，不应直接编译或替换系统 Explorer。
