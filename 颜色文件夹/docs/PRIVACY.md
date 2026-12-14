# 隐私说明

文件夹颜色 1.0 默认完全离线运行：

- 不连接网络。
- 不上传文件夹路径、文件名或颜色选择。
- 不安装遥测、广告或后台扫描服务。
- 不递归扫描磁盘寻找文件夹。
- `doctor` 和 `inspect` 只把 JSON 输出到当前本机进程标准输出。

本地保存的数据仅用于恢复与安装维护：

- `%LocalAppData%\DIYWindows\FolderColor\backups`：用户原始 `desktop.ini` 备份。
- `%LocalAppData%\DIYWindows\FolderColor\settings.ini`：颜色方案、自定义顺序和功能开关。
- `%LocalAppData%\DIYWindows\FolderColor\icons\presets`：用户主动导入的自定义 ICO 方案。
- `%LocalAppData%\DIYWindows\FolderColor\install-state.json`：版本、架构、文件哈希和安装状态。
- `%ProgramData%\DIYWindows\FolderColor`：机器级 Explorer 属性架构安装状态。

诊断输出可能包含用户主动检查的完整文件夹路径。向他人发送诊断内容前，应先确认路径中没有敏感名称。
