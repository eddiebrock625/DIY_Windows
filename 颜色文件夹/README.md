# 颜色文件夹（原生版）

> 当前已达到 1.0 签名前发布候选基线。商业边界、安装升级策略和质量门禁见 [`docs/COMMERCIAL_REDESIGN.md`](docs/COMMERCIAL_REDESIGN.md)；GUI 接入合同见 [`docs/GUI_INTEGRATION.md`](docs/GUI_INTEGRATION.md)。兼容合同集中记录在 [`config/product-contract.json`](config/product-contract.json)，日常完整回归入口为 `Test-All.ps1`。

通过 Windows 原生 `SHGetSetFolderCustomSettings` / `desktop.ini` 机制为单个文件夹设置颜色图标。着色核心是静态链接的 x64 C++ EXE，可在 Windows 10/11 x64 原生运行，并通过 Windows 11 ARM64 的系统 x64 仿真运行；排序与分组使用 Windows Property System 原生“颜色”属性，不再提供独立排序右键命令，也不向 Explorer 注入 DLL。不依赖 AutoHotkey、.NET 或其他应用运行时。

## 使用

1. 双击 `安装右键菜单.cmd`。
2. 在资源管理器中右键一个文件夹。
3. 选择“文件夹颜色”，再选择红、橙、黄、绿、蓝、紫或灰。
4. 在目录空白处右键，可直接使用“排序方式”→“颜色”或“分组依据”→“颜色”。
5. 选择“恢复原样”可恢复这个文件夹此前的 `desktop.ini` 和系统属性。

内置 `classic`、`pastel`、`vivid`、`dark` 四套颜色方案。颜色顺序可自定义；核心使用隐藏数值权重为 Explorer 排序，不改变“红色/蓝色”等分组标签。右键菜单内置“同步同级颜色排序”，目录空白处也可同步当前目录。

配置层已对 GUI 开放稳定 JSON/CLI 合同，包含预设切换、7 色拖拽等价排序、可用颜色子集、总开关、右键菜单开关、Explorer 元数据开关和同步菜单开关。

着色命令按需启动 `FolderColor.exe`，完成后立即退出。排序和分组由 Explorer 自己完成，没有托盘、自建常驻进程、后台扫描或排序时进程启动。

## Explorer 原生排序与分组

工具把颜色保存为独立的 Windows Property System 属性 `DIYWindows.FolderColor.Color`，不占用用户的普通 `System.Keywords` 标签：

- “排序方式”菜单中直接出现“颜色”。
- “分组依据”菜单中直接出现“颜色”。
- 详细信息视图提供可点击的“颜色”列。
- 排序和分组读取同一个私有颜色属性，同色内再按名称排列；普通文件或文件夹自己的 `System.Keywords` 标签不会干扰颜色顺序，也不会显示内部颜色令牌。
- 分组显示红色、橙色、黄色、绿色、蓝色、紫色或灰色。旧版已着色文件夹需要重新选择一次相同颜色，或运行一次当前目录迁移，补齐统一的排序/分组属性。
- 操作完全由当前 Explorer 视图按属性完成，不枚举项目树、不读取子目录，也不启动 EXE 或 DLL。

“颜色”是机器级 Windows 属性架构，因此首次安装资源管理器适配需要一次管理员授权。安装器只扩展常用文件夹视图模板的 `ColumnList`，保留名称、日期、类型、大小、云同步状态等原生可见列的顺序，再把颜色追加到可见列末尾；它会逐值记录安装前状态，卸载时仅在值仍与本工具写入结果一致时恢复，检测到其他程序的后续修改则拒绝覆盖。

安装和卸载启动器优先使用 PowerShell 7；没有安装时自动回退到 Windows 10/11 自带的 Windows PowerShell 5.1。发布脚本使用 UTF-8 BOM，中文不会依赖系统 ANSI 代码页解析。

## 可恢复机制

- 第一次着色时，工具会记录文件夹原来的只读和系统属性；Windows 原生接口负责设置定制标记，恢复时准确还原。
- 如果文件夹已有 `desktop.ini`，会先原样备份，再写入颜色配置。
- 备份使用 GUID 标识；文件夹移动后仍可从 `desktop.ini` 中找到对应备份。
- 恢复时不会盲目删除已有配置，而是恢复原文件。
- 每次换色都通过 Windows Shell 原生接口强制写入，再只刷新目标文件夹和父目录；不会重建全局图标缓存或重启 Explorer。

## 安全设计

- 文件夹颜色菜单仍只注册在 `HKCU` 当前用户范围。
- “颜色”属性架构按 Windows 要求注册为机器级架构并存放在 Program Files；安装/卸载需要管理员权限。
- Explorer 模板的每个原始值、安装值和架构哈希都记录在 `%ProgramData%\DIYWindows\FolderColor`，安装失败会回滚，卸载不会覆盖第三方后续改动。
- 拒绝磁盘根目录、符号链接、目录联接和其他重解析点，避免修改到意外目标。
- 每个目标文件夹使用独立命名互斥锁，防止并发写入互相覆盖。
- 已有 `desktop.ini` 先进行字节级备份并复读校验；连续换色沿用同一个原始备份。
- 写入失败会恢复操作前的文件字节、文件属性和目录属性。
- 原始备份缺失或标识不合法时直接拒绝修改。
- 用户原始 `desktop.ini` 设置 4 MiB 输入上限，UTF-16 转换后的受管文件设置 9 MiB 恢复上限，避免异常文件导致过量内存占用，同时保证成功着色后一定可恢复。
- 图标路径固定来自程序部署目录，不执行文件夹内的脚本或命令。
- 排序与分组只使用 Windows Property System 的声明式属性架构，没有任何本工具 DLL 被 Explorer 加载。
- 不安装文件系统监控器、不创建排序线程、不扫描子目录；菜单选择后的性能路径与名称/日期排序相同，均由 Explorer 内部完成。
- EXE 启用 DEP、ASLR、高熵地址、Control Flow Guard 和 CET，使用静态运行库。

本机构建的 EXE 未进行商业代码签名；其 SHA-256 可通过 `Get-FileHash .\bin\FolderColor.exe` 核对。

运行时文件和备份位于：

`%LocalAppData%\DIYWindows\FolderColor`

## 卸载右键菜单

双击 `卸载右键菜单.cmd`。

卸载会先恢复 Explorer 视图模板并注销“颜色”属性架构，再移除右键菜单；不会删除图标和备份，以免已经着色的文件夹失去图标。建议先对不再需要颜色的文件夹执行“恢复原样”。

## 开发文件

- `native\FolderColor.cpp`：原生 Win32 核心、事务恢复和颜色属性写入。
- `schema\FolderColor.propdesc`：Explorer“颜色”列、排序别名和分组显示规则。
- `Install-ExplorerIntegration.ps1`：机器级属性架构与 Explorer 视图模板事务安装。
- `Uninstall-ExplorerIntegration.ps1`：冲突检测、逐值恢复和属性架构注销。
- `build-native.ps1`：Visual Studio 2022 x64/ARM64 安全编译脚本，自动核验 DEP、ASLR、CFG、CET 等缓解。
- `bin\FolderColor.exe`：编译后的原生程序。
- `icons`：四套内置预设、稳定 `current` 别名和七色多尺寸 ICO/PNG。
- `tools\generate_icons.py`：确定性图标生成脚本。
- `安装右键菜单.ps1`：部署运行文件并注册当前用户右键菜单。
- `Update-ContextMenu.ps1`：按当前顺序、颜色和开关重建右键菜单。
- `Import-ColorPreset.ps1`：安全、校验后导入七色自定义 ICO 方案。
- `卸载右键菜单.ps1`：备份并移除当前用户右键菜单。
- `tests\Test-Native.ps1`：隔离安全与恢复回归测试。
- `tests\Test-Settings.ps1`：预设、自定义导入、排序、开关和 GUI 合同回归。

重新编译：

```powershell
pwsh -NoProfile -File .\build-native.ps1
```

运行回归测试：

```powershell
pwsh -NoProfile -File .\Test-All.ps1
```

需要额外验证用户级 Explorer 模板复制时使用：

```powershell
pwsh -NoProfile -File .\Test-All.ps1 -IncludeRegistryOverlay
```

包含内存与发布门禁的候选版测试：

```powershell
pwsh -NoProfile -File .\Test-All.ps1 -IncludeRegistryOverlay -IncludeMemory -IncludeRelease
```
