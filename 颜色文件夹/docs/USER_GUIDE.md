# 文件夹颜色 1.0 用户指南

## 系统要求

- Windows 10 22H2 x64，或 Windows 11 x64/ARM64。Windows 11 ARM64 目前通过系统内置的 x64 应用仿真运行。
- 本机 NTFS 文件夹体验最佳。
- 安装颜色列、排序和分组功能需要管理员授权；基本着色菜单安装在当前用户范围。

Windows 10 已验证构建为 19045。Windows 11 使用同一 Win32/Shell API；1.0 版采用经典 Explorer 菜单，因此在 Windows 11 中需要右键文件夹后选择“显示更多选项”。这样不会向 Explorer 注入执行着色事务的代码，稳定性优先。

## 安装

1. 解压完整发布包，不要只复制 EXE。
2. 双击 `环境诊断.cmd`，确认原生核心和安装预检通过。
3. 双击 `安装右键菜单.cmd`。
4. 如需颜色列、排序和分组，接受一次管理员授权。
5. 安装结束后按提示重启 Windows 资源管理器，使属性架构缓存生效。

安装程序会检查系统版本、CPU 架构、7 套图标、核心自检、已有注册表项所有权和发布文件哈希。安装失败时会恢复先前程序文件和右键菜单。

## 使用

- Windows 10：右键一个文件夹 → “文件夹颜色”。
- Windows 11：右键一个文件夹 → “显示更多选项” → “文件夹颜色”。
- 选择红、橙、黄、绿、蓝、紫或灰。
- 选择“恢复原样”可恢复着色前的 `desktop.ini` 和文件夹属性。
- 详细信息视图中可以显示“颜色”列，并使用 Explorer 原生排序或分组。
- 在文件夹菜单中选择“同步同级颜色排序”，或在目录空白处选择“同步当前目录颜色排序”，可将新顺序写入已着色的直接子目录。

## 颜色方案和自定义顺序

内置四套方案：`classic`、`pastel`、`vivid` 和 `dark`。安装后可使用以下命令切换：

```powershell
$core = "$env:LOCALAPPDATA\DIYWindows\FolderColor\FolderColor.exe"
& $core settings-set-preset pastel
```

使用自定义 ICO 方案：

```powershell
& "$env:LOCALAPPDATA\DIYWindows\FolderColor\Import-ColorPreset.ps1" `
  -PresetId my-brand -SourceDirectory "D:\MyIcons" -Activate
```

源目录需包含以 7 个颜色 key 命名的 `.ico` 文件。导入器不覆盖同名方案，因此更新设计时请使用新方案标识。

自定义顺序的命令接口示例：

```powershell
& $core settings-set-order "blue,red,orange,yellow,green,purple,gray"
& $core migrate-children "D:\需同步的目录"
```

顺序接口就是未来 GUI 拖拽列表的提交边界。完整的 JSON 和开关合同见 `docs\GUI_INTEGRATION.md`。

## 诊断命令

发布包内：

```powershell
.\bin\FolderColor.exe version
.\bin\FolderColor.exe doctor
.\bin\FolderColor.exe inspect "D:\目标文件夹"
```

安装后：

```powershell
& "$env:LOCALAPPDATA\DIYWindows\FolderColor\FolderColor.exe" doctor
```

所有诊断结果均为 UTF-8 JSON，便于支持人员和自动化工具读取。

## 数据和恢复

- 原始 `desktop.ini` 备份保存在 `%LocalAppData%\DIYWindows\FolderColor\backups`。
- 单个用户原始 `desktop.ini` 最大支持 4 MiB；产品转换后的受管文件最大读取 9 MiB。
- 超过边界的文件会在修改前拒绝，不会截断。
- 卸载默认保留图标资源和恢复备份，防止已着色文件夹突然失去图标。

## 已知边界

- 不修改磁盘根目录、符号链接、目录联接或其他重解析点。
- 路径长度限制为 259 个字符，这是当前使用的 Windows Shell 文件夹定制接口兼容边界。
- 本机模式使用安装位置中的图标；将文件夹移动到另一台电脑时，对方也需要安装本产品。
- SMB、可移动盘、FAT/exFAT、ReFS 和云占位文件受文件系统、权限与 Explorer 缓存影响，1.0 版不作为发布阻断级支持目标。
