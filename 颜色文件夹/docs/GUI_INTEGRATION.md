# GUI 接入合同

本文档是未来桌面 GUI 与原生核心之间的稳定边界。GUI 不应直接改写 `desktop.ini`、注册表或 `settings.ini`，而应通过下列命令读写。

## 读取快照

```powershell
FolderColor.exe settings-get
```

成功时向标准输出写入 UTF-8 JSON：

```json
{
  "schemaVersion": 1,
  "activePreset": "classic",
  "availablePresets": ["classic", "dark", "pastel", "vivid"],
  "colorOrder": ["red", "orange", "yellow", "green", "blue", "purple", "gray"],
  "enabledColors": ["red", "orange", "yellow", "green", "blue", "purple", "gray"],
  "features": {
    "master": true,
    "contextMenu": true,
    "explorerMetadata": true,
    "syncMenu": true
  }
}
```

GUI 必须根据 `schemaVersion` 解析；不识别的版本应停止写入并提示升级 GUI。所有写命令成功后也返回同格式的完整快照，GUI 应以返回值刷新界面，不要假定写入值已生效。

## 拖拽排序

颜色顺序必须是全部 7 个 key 各出现一次。GUI 在 drop 事件结束后一次性提交：

```powershell
FolderColor.exe settings-set-order "blue,red,orange,yellow,green,purple,gray"
```

核心会校验缺失、重复和未知颜色，并以原子替换方式写入设置。Explorer 的显示标签始终是“红色/蓝色”等可读文字，排序使用独立隐藏的 `DIYWindows.FolderColor.SortRank` 数值属性，因此拖拽不会污染用户标签。

改变顺序后，对用户选定的当前目录执行：

```powershell
FolderColor.exe migrate-children "D:\目标目录"
```

该操作只枚举一层直接子目录，采用流式处理，不把整个目录列表留在 RAM 中。右键菜单中的“同步同级颜色排序”等价调用 `migrate-parent <folder>`。

## 预设和自定义方案

切换现有方案：

```powershell
FolderColor.exe settings-set-preset pastel
```

导入方案时，源目录必须包含 `red.ico`、`orange.ico`、`yellow.ico`、`green.ico`、`blue.ico`、`purple.ico`和 `gray.ico`。标识只允许小写字母、数字和连字符，最长 32 个字符：

```powershell
Import-ColorPreset.ps1 -PresetId my-brand -SourceDirectory "D:\MyIcons" -Activate
```

导入器拒绝重解析点、缺失图标、空文件、单图标超过 4 MiB 以及同名覆盖；复制后逐文件校验 SHA-256，再提交整个方案目录。成功后输出 JSON，可直接由 GUI 解析。

方案切换会更新稳定的 `icons\current` 和兼容别名，既有已着色文件夹无需重写 `desktop.ini`。

## 开关与颜色可用性

```powershell
FolderColor.exe settings-set-feature master 0
FolderColor.exe settings-set-feature contextMenu 1
FolderColor.exe settings-set-feature explorerMetadata 1
FolderColor.exe settings-set-feature syncMenu 1
FolderColor.exe settings-set-colors "red,blue,gray"
```

- `master`：禁止新着色，但仍允许“恢复原样”；右键菜单会标记为已关闭并只保留恢复入口，避免用户无法退出。
- `contextMenu`：控制文件夹右键子菜单。
- `explorerMetadata`：控制颜色列和排序权重是否写入受管文件夹。
- `syncMenu`：控制排序同步命令是否出现在右键菜单。
- `settings-set-colors`：允许非空子集，顺序仍由 `colorOrder` 决定。

修改菜单相关设置后调用：

```powershell
Update-ContextMenu.ps1
```

该脚本从 `settings-get` 重建当前用户的菜单，只覆盖带有 `DIYWindows.FolderColor` 所有权标记的键。GUI 建议在多个设置修改完成后只调用一次，避免不必要的 Shell 刷新。

## 进程和错误合同

- 成功退出码为 `0`；参数、权限、路径或数据验证失败为非 `0`。
- GUI 应使用参数数组启动进程，不要拼接经由 shell 二次解析的命令字符串。
- 标准输出为机器可读 JSON。GUI 可设置 `FOLDERCOLOR_ERROR_STDERR=1` 将错误详情定向到标准错误。
- 不需要常驻进程、文件系统监控器或定时器。每个命令按需启动并退出。
