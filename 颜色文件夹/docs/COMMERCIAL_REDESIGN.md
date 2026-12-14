# 文件夹颜色商业版重设计方案

状态：长期工程方向；当前仓库已完成可分发的 1.0 初始商业版候选。  
目标：把现有工程样机演进为可签名、可安装、可升级、可诊断、可回滚的 Windows 产品，同时保持着色操作轻量、无常驻扫描、Explorer 崩溃隔离。

当前 1.0 已完成：版本资源、`version/doctor/inspect` JSON 诊断、流式低内存迁移、4/9 MiB 双层内存边界、Windows 10/11 manifest、PowerShell 5.1/7 安装预检、文件与菜单回滚安装、x64 Release 构建、安全缓解核验、发布哈希清单和六类回归门禁。WinUI 管理应用、Windows 11 一级现代菜单、受信任代码签名和原生 ARM64 仍属于后续增强，不作为 1.0 初始商业版的虚假完成项。

## 1. 结论

现有原生着色核心应保留并重构，不应推倒重写。它已经具备字节级备份、失败回滚、重解析点拒绝、并发互斥、Shell 定向刷新和私有颜色属性等重要能力，基线回归测试也已通过。

当前版本不能直接作为商业产品发布。主要缺口如下：

1. `FolderColor.cpp` 同时承担事务引擎、迁移、Explorer 自动化、历史 UI 和命令行入口，职责过多。
2. 安装依赖多份 PowerShell/CMD 脚本，右键菜单、属性架构、旧 COM 清理和文件部署不是同一个可恢复事务。
3. 没有正式版本、升级图、诊断包、结构化日志、崩溃报告和支持生命周期。
4. 仅有 x64 手工构建，没有 ARM64、签名、SBOM、可复现发布和干净虚拟机验收。
5. 颜色、标签、排序令牌在 C++、XML、PowerShell、图标之间重复维护，容易漂移。
6. 现有绝对图标路径适合本机，但不适合跨机器、U 盘或共享目录；产品层还没有向用户解释这一边界。
7. Explorer 属性架构属于机器级且有缓存，升级时不能把它当作普通配置文件任意修改。

## 2. 产品定位

### 2.1 核心价值

- 两次点击给文件夹着色，恢复时不损坏原有 `desktop.ini`。
- 在 Explorer 中按颜色查看、排序和分组。
- 支持多选批量着色、最近操作撤销、备份健康检查和问题诊断。
- 默认无后台进程、无目录树扫描、无云端依赖。
- 卸载程序不破坏已着色文件夹，并明确提示图标可用性影响。

### 2.2 默认支持范围

- 主支持：仍处于微软支持周期的 Windows 11 x64 与 ARM64。
- 兼容支持：Windows 10 22H2/ESU，仅保留经典右键菜单和核心着色；不承诺新的 Windows 11 菜单体验。
- 文件系统：本机 NTFS 为发布阻断级测试目标；ReFS、FAT/exFAT、可移动盘和 SMB 为明确标注能力等级的兼容目标。
- 默认拒绝：磁盘根目录、重解析点、Windows/Program Files 等受保护目录、无法建立可靠备份的目标。

### 2.3 非目标

- 不通过重命名文件夹实现“排序”。
- 不注入长期执行逻辑到 Explorer。
- 不安装文件系统过滤驱动。
- 不递归扫描用户磁盘寻找已着色文件夹。
- 不把遥测作为功能使用前提。

## 3. 用户体验

### 3.1 Explorer 快速操作

右键文件夹后显示“文件夹颜色”，一级菜单展示最近使用的 5 个颜色和“更多颜色”。多选时对所有可写目标执行同一操作；结果页必须分别列出成功、跳过和失败项，不能用一个成功提示掩盖部分失败。

Windows 11 使用 `IExplorerCommand` 提供现代菜单。扩展 DLL 只负责读取选择、生成菜单并启动独立命令宿主，不在 Explorer 进程内修改文件、解析 `desktop.ini`、访问网络或加载 UI 框架。Windows 10 和兼容模式继续使用经典注册表 verb。

### 3.2 管理应用

管理应用提供四个页面：

- 首页：拖入文件夹、选择颜色、最近操作和一键撤销。
- 调色板：内置色、用户自定义色、深浅主题预览和可访问性对比检查。
- 已管理文件夹：只展示用户主动添加或最近操作形成的目录，不进行全盘发现。
- 诊断：安装状态、属性架构、菜单注册、备份完整性、日志导出和修复入口。

### 3.3 图标可移植模式

- 本机模式（默认）：`desktop.ini` 引用安装目录中的签名图标；文件夹内不增加图标文件，体积最小。
- 可移植模式（显式选择）：在目标文件夹保存隐藏、系统属性的产品图标副本；移动到其他电脑时更可能保持外观。应用前必须解释共享目录权限、杀毒软件和非 Windows 客户端的差异。

## 4. V2 目标架构

```text
Explorer
  └─ FolderColor.CommandExtension.dll   极薄、无状态、故障隔离
       └─ 启动 FolderColor.CommandHost.exe
            └─ FolderColor.Core.dll     唯一的着色/恢复/检查事务引擎

FolderColor.App.exe                     WinUI 3 管理与诊断界面
  └─ FolderColor.Core.dll

FolderColor.Setup                       安装、升级、修复、卸载
  ├─ MSI：Program Files、属性架构、经典菜单、卸载信息
  └─ MSIX/稀疏包：Windows 11 IExplorerCommand 身份与注册
```

### 4.1 Core

使用 C++20，保持 Win32/Shell 原生实现，并拆成以下模块：

- `path_policy`：规范化、卷/文件系统能力探测、重解析点与受保护目录策略。
- `desktop_ini_store`：编码、属性、原始内容快照和产品标记读写。
- `backup_store`：备份、SHA-256、ACL、索引、孤儿检测和恢复。
- `folder_transaction`：apply/restore/migrate/inspect 的事务状态机。
- `shell_refresh`：最小范围通知与缓存刷新。
- `property_metadata`：私有属性值和版本迁移。

Core 不显示 MessageBox，不读取注册表菜单，不了解 WinUI。所有 API 返回稳定错误码、用户可读消息、Win32/HRESULT 原因和关联 ID。

### 4.2 CommandHost

命令宿主解析来自 Explorer 或命令行的目标列表，调用 Core，并输出 UTF-8 JSON 或启动轻量结果 UI。外部自动化接口必须版本化，例如：

```text
foldercolor apply --color blue --path <path> --json
foldercolor restore --path <path> --json
foldercolor inspect --path <path> --json
foldercolor doctor --json
```

退出码分为成功、部分成功、用户输入错误、权限错误、冲突、备份损坏、平台不支持和内部错误；不能继续使用所有失败都返回 `1` 的模式。

### 4.3 管理应用

采用独立进程 WinUI 3，不让 Windows App SDK 进入 Explorer。默认采用有包身份的框架依赖部署，以获得系统服务化更新和较小安装体积；企业离线包另提供自包含构建。UI 与 Core 之间使用稳定 C ABI 或本地 RPC，避免把 C++ 内部类型暴露成长期兼容合同。

### 4.4 Explorer 属性架构

保留当前 `.propdesc` 方案用于颜色列、排序和分组。属性标识一旦发布即视为不可变合同。需要不兼容变更时创建 V2 `PROPERTYKEY` 并提供迁移，而不是覆盖已发布定义。安装、修复和卸载均在全新进程中验证实际注册结果。

## 5. 数据与事务

### 5.1 元数据

V2 标记至少包含：

- `FormatVersion`
- `ProductId`
- `ColorId`
- `Mode`（Local/Portable）
- `BackupId`
- `OriginalIniExists`
- `OriginalIniHash`
- `OriginalIniAttributes`
- `OriginalFolderAttributes`
- `LastTransactionId`

不得在 `desktop.ini` 中保存用户身份、机器名或遥测标识。

### 5.2 事务状态机

每个目标必须遵循：

```text
Validate → Lock → Snapshot → Persist backup → Stage change
        → Shell commit → Verify → Notify → Commit journal
```

任何一步失败都执行逆向补偿。若补偿也失败，必须保留备份和事务日志，返回 `RecoveryRequired`，不能吞掉回滚错误。锁应优先基于卷序列号与 File ID，而不是仅基于可变路径哈希；提交前再次确认打开句柄仍指向同一目录，降低路径替换和 TOCTOU 风险。

### 5.3 备份

- 默认位于 `%LocalAppData%\DIYWindows\FolderColor\data`，仅当前用户可写。
- 备份内容不可覆盖；索引记录 SHA-256、创建版本、目标 File ID 和状态。
- 恢复成功后进入可清理状态，不立即永久删除；保留一个可配置宽限期以支持撤销。
- 清理只删除索引明确拥有、哈希匹配、位于固定数据根下且不是重解析点的对象。

## 6. 安装、升级与卸载

- 使用签名的 WiX MSI/Burn 安装包，不把 `.cmd`/PowerShell 作为最终用户主入口。
- per-machine 安装到 `%ProgramFiles%\DIYWindows\FolderColor`，属性架构使用绝对路径注册。
- 安装包记录组件所有权；升级只替换自身拥有且版本匹配的文件/注册项。
- 升级顺序为：兼容性预检、停止新命令、安装 side-by-side 新核心、迁移注册、全新进程验证、切换入口、保留回滚版本。
- 卸载提供“保留现有颜色”和“恢复最近管理的文件夹”两个明确选项。第二项必须先生成影响清单并由用户确认。
- x64 与 ARM64 使用独立原生二进制；安装器禁止架构不匹配的 Explorer DLL。

## 7. 安全、隐私与可观测性

- 所有发布二进制和安装包使用组织代码签名；CI 生成 SHA-256、SBOM 和依赖许可清单。
- 编译启用 `/guard:cf`、`/CETCOMPAT`、ASLR、DEP、SDL 检查和警告即错误；发布前运行静态分析和二进制缓解检查。
- Explorer DLL 禁止网络、动态脚本、可写目录 DLL 搜索和第三方插件加载。
- 日志默认本地保存、自动脱敏路径用户名、滚动限制大小；用户主动导出诊断包时展示将包含的内容。
- 可选崩溃报告必须单独同意；基础功能在离线、禁遥测环境下完整可用。

## 8. 质量门禁

每个发布候选必须同时通过：

1. Core 单元测试、故障注入、模糊测试和 1,000 次并发换色/恢复循环。
2. Windows 11 x64/ARM64 干净虚拟机的安装、升级、修复、卸载测试。
3. NTFS、ReFS、exFAT、SMB、OneDrive Files On-Demand 的能力矩阵；不支持项返回明确原因。
4. 中英文系统、Unicode/emoji/超长路径、受限 ACL、只读介质、断电式中断恢复。
5. Explorer 压力测试：扩展超时、宿主崩溃、错误图标、千项多选均不能拖垮 Explorer。
6. 从当前 FormatVersion 4 升级到 V2，再回滚到旧版本的兼容测试。
7. 安装包签名、哈希、SBOM、病毒扫描和二进制安全缓解自动核验。

## 9. 分阶段路线图

### Phase 0：基线与合同（当前）

- 固化产品标识、7 色、属性键和 FormatVersion 4 产品契约。
- 提供统一非编译测试入口。
- 记录现有行为、风险、支持边界和 V2 架构。
- 退出条件：现有回归全部通过，重复定义由契约测试约束。

### Phase 1：Core 拆分与可靠性（建议 2 个迭代）

- 从单文件提取 Core、CLI、错误模型和结构化日志。
- 增加 `inspect`、`doctor`、JSON 输出、细分退出码。
- 引入 File ID 锁、事务日志、备份哈希和恢复宽限期。
- 删除编译屏蔽的旧排序 UI；保留明确版本的迁移命令。
- 退出条件：旧测试等价通过，新故障注入与并发门禁通过。

### Phase 2：安装与 Explorer 入口

- 建立 x64/ARM64 CMake/VS 解决方案、WiX 安装包和稀疏 MSIX。
- 实现极薄 `IExplorerCommand`，经典菜单作为兼容回退。
- 建立安装/升级/修复/卸载自动化矩阵。
- 退出条件：Explorer 进程中无 Core、UI 或网络逻辑；干净机全流程通过。

### Phase 3：管理应用与可移植模式

- 完成 WinUI 3 管理、批量操作、撤销、调色板和诊断导出。
- 增加 Local/Portable 两种图标策略及迁移。
- 进行无障碍、DPI、多语言和键盘操作验收。

### Phase 4：商业发布

- 代码签名、渠道更新、隐私政策、许可、支持文档和恢复手册。
- 分阶段发布：内部 → 小范围 Beta → 稳定版；每阶段设崩溃率和回滚阈值。

## 10. 当前仓库立即执行的规则

- `config/product-contract.json` 是当前兼容合同；发布前由代码生成替代人工复制。
- `Test-All.ps1` 是日常回归入口；机器级安装测试和遗留代理测试显式选择，不混入快速测试。
- 在 Phase 1 完成前，不继续向 `FolderColor.cpp` 增加 UI 或安装逻辑。
- 新功能必须说明支持的文件系统、权限模型、失败补偿和卸载行为。
- 任何会改变 `PROPERTYKEY`、排序令牌、备份格式或右键命令参数的修改都必须提供迁移测试。

## 11. 官方技术依据

- Microsoft Learn：How to Customize Folders with Desktop.ini  
  https://learn.microsoft.com/windows/win32/shell/how-to-customize-folders-with-desktop-ini
- Microsoft Learn：PSRegisterPropertySchema  
  https://learn.microsoft.com/windows/win32/api/propsys/nf-propsys-psregisterpropertyschema
- Microsoft Learn：Add a File Explorer context menu command to a packaged desktop app  
  https://learn.microsoft.com/windows/apps/desktop/modernize/integrate-packaged-app-with-file-explorer
- Microsoft Learn：Windows App SDK deployment overview  
  https://learn.microsoft.com/windows/apps/package-and-deploy/deploy-overview
