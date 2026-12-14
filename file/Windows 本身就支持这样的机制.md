颜色文件夹

不过先区分一下：**Windows 原生并没有“给某个文件夹设置颜色”的属性**。资源管理器看到的黄色文件夹，本质上是 Shell 根据文件夹类型显示的图标。所以所谓：

> 蓝色文件夹 / 红色文件夹 / 绿色文件夹

通常实际做法是给这个文件夹指定一套不同颜色的 `.ico` 图标。

最干净的方案甚至不需要修改 Explorer，不需要注入 DLL，也不需要 Root/管理员级别的系统魔改。

### Windows 本身就支持这样的机制

假设：

```text
D:\Projects\AltProton\
```

在里面创建：

```text
desktop.ini
```

内容：

```ini
[.ShellClassInfo]
IconResource=C:\Users\你的用户名\FolderIcons\blue.ico,0
```

然后给文件夹设置 System 属性、给 `desktop.ini` 设置隐藏/系统属性：

```cmd
attrib +s "D:\Projects\AltProton"
attrib +h +s "D:\Projects\AltProton\desktop.ini"
```

Explorer 刷新以后：

```text
📁 普通文件夹
🔵 AltProton
🟢 Completed
🔴 Important
🟣 Archive
```

这里的“🔵”不是一个小圆点，而是**整个文件夹图标可以变成蓝色**。

------

而这和 AHK 结合起来就很有意思了。

例如我们可以规定：

```text
Ctrl + Alt + 1    红色文件夹
Ctrl + Alt + 2    橙色文件夹
Ctrl + Alt + 3    黄色文件夹
Ctrl + Alt + 4    绿色文件夹
Ctrl + Alt + 5    蓝色文件夹
Ctrl + Alt + 6    紫色文件夹
Ctrl + Alt + 0    恢复 Windows 默认
```

你在 Explorer 里：

1. 选中一个文件夹；
2. 按 `Ctrl + Alt + 5`；
3. AHK 获取当前选中的文件夹；
4. 自动生成 `desktop.ini`；
5. 自动设置 attributes；
6. 通知 Explorer 刷新；
7. 文件夹马上变蓝。

甚至可以做得更像 macOS Finder：

```text
┌────────────── 文件夹颜色 ──────────────┐
│                                        │
│   🔴   🟠   🟡   🟢   🔵   🟣   ⚫    │
│                                        │
│         恢复默认                       │
└────────────────────────────────────────┘
```

按一个快捷键弹出来，鼠标点颜色即可。

### 还可以顺便把“颜色”做成语义

这个我觉得比单纯美化更有价值：

```text
🔴 红色    紧急 / Important
🟠 橙色    正在进行
🟡 黄色    待处理
🟢 绿色    已完成
🔵 蓝色    开发项目
🟣 紫色    归档
⚫ 灰色    暂停
```

于是你的：

```text
Projects
├── 🔵 Liberso
├── 🟠 luftFlow
├── 🟢 OldWebsite
├── 🔴 ProductionIssue
└── 🟣 Archive
```

一眼就能看出状态。

而且并不改变：

- 文件内容
- NTFS 结构
- 文件夹权限
- Explorer 核心程序

删掉 `desktop.ini` / 清掉属性就恢复正常。

### 更进一步：甚至可以修改“文件夹形状”

因为实际上换的是 icon，所以不仅限于颜色。

可以是：

```text
普通项目      📁
Git 项目      带 Git 标志的文件夹
C++           带 C++ Logo
Python        带 Python Logo
Docker        带 Docker Logo
Archive       半透明/归档造型
Private       带锁
Server        服务器图案
```

例如 AHK 检测到：

```text
.git
```

就自动给它套：

```text
Git Folder.ico
```

检测：

```text
Dockerfile
docker-compose.yml
```

自动变成 Docker 文件夹。

检测：

```text
.idea
*.sln
```

自动套开发项目图标。

这已经有点像在 Windows Explorer 上加一层自己的“语义 UI”了。

------

还有一种方案是安装 **Shell Extension**，直接在右键菜单增加：

```text
右键文件夹
   ↓
Folder Color
   ├─ Red
   ├─ Orange
   ├─ Yellow
   ├─ Green
   ├─ Blue
   ├─ Purple
   └─ Default
```

市面上确实有 Folder Painter、Folder Marker 这类工具。

但如果只是你自己使用，我反而更倾向于：

**AHK + desktop.ini + 一套自己的 SVG→ICO 文件夹资源。**

原因很简单：没有第三方 Shell DLL 注入 Explorer，哪天不想用了直接删掉脚本即可。

而且可以把我们前面那个**角落回收站**也塞进同一个：

```text
MyWindows.ahk
```

里面。最后就会变成一套你自己的 Windows UX：

```text
MyWindows
│
├── HotCorner
│   └── 拖到右上角 → 回收站
│
├── FolderColor
│   ├── 红
│   ├── 黄
│   ├── 绿
│   └── 蓝
│
├── FolderIcons
│   ├── Git
│   ├── Docker
│   └── Archive
│
├── WindowManager
│
└── Shortcuts
```

这种方式比直接魔改 Explorer.exe 安全得多，也很好恢复。