# DIY Desktop Engine 当前状态、未完成事项与后续开发交接

> **2026-08-20 23:53 更新：本节覆盖下方原始交接中的“0.7.0 尚未构建/验证”结论。** 该交接之后的 P0 实施、测试和 x64 Release 已完成；下方长文保留作为问题来源、设计依据和尚未完成的外部认证清单。

## 0. 0.7.0 实施完成更新

### 已完成

- 建立本地 Git 基线并冻结原始交接状态；当前开发成果可用 Git diff/commit 追踪。
- `cargo fmt --check`、`cargo check --locked`、`cargo clippy --locked --all-targets -- -D warnings` 全部通过。
- `cargo test --locked`：83/83 通过，0 失败、0 忽略。
- 配置读取在 JSON 解析前执行 1 MiB 实际字节硬上限；父进程动作/事件预算执行联合校验。
- 插件与内部 worker 共享全局进程树并发和聚合内存许可；Job Object 在创建时绑定 RAM、活动进程与 CPU 硬帽。
- 回收、打开路径、URI 和 Shell 目标均通过可取消、可超时的同 EXE 隔离 worker 执行。
- EventHub 使用原子 `events.runtime.json`、每实例随机令牌、2 秒认证 deadline 和认证 ACK；正常退出删除描述文件。
- Resource Governor 在插件扫描和窗口创建前启动；持续硬阈值无法正常收尾时有 10 秒最终进程级安全退出边界。
- Studio 维护 `.previous`、`.last-good`、`.factory-safe` 三层恢复；所有候选失败时保持引擎停止，Windows 原生桌面继续工作。
- Studio 真实浏览器联调通过：统一页面、区域编辑、动作提供器、显示器/DPI/网格、可移动预览和文件夹颜色页均可用，控制台无错误。
- 发布包内 `validate`、`doctor`、5/12 秒 smoke、事件认证与 30 秒 RAM/句柄采样通过；FolderColor 两个动作被发现且默认使用 SHA-256 包摘要固定信任。
- 30 秒 Release 稳态：私有内存 2.34 MiB → 2.28 MiB，句柄 174 → 171，退出码 0；未发现运行描述、监听或子进程残留。

### 当前唯一应交付的 x64 笔记本迁移包

- 目录：`D:\DIY_windows\desktop-engine\dist\diy-desktop-engine-x64-20260820-235330`
- ZIP：`D:\DIY_windows\desktop-engine\dist\diy-desktop-engine-x64-20260820-235330.zip`
- ZIP SHA-256：`2A720A03FA7F1DD11EB6CA7F9EEA78F6846397F93F0ACCA3CDB5457DB0E054E9`
- 版本：`0.7.0`，x64，静态 CRT，Windows 10 1809+ / Windows 11，`asInvoker`、`uiAccess=false`，未签名开发构建。
- 包内逐文件 `SHA256SUMS.txt` 已重新计算并逐项复核，无不匹配项。

### 仍未完成、不能虚假宣称已完成

- 尚未完成真实 Windows 10/11、多屏/混合 DPI、不同 GPU、睡眠唤醒、电池模式和 Wallpaper Engine 设备矩阵；当前只在本机 Windows x64、单屏 1920×1080、96 DPI 验证。
- 尚未完成 24/72 小时长期运行、Explorer 重启/热插拔/OLE 恶意对象/大量插件目录等压力与模糊测试。
- 尚未实现通用 GPU 动画渲染宿主和对第三方壁纸纹理的直接扭曲；当前交付的是事件、动画绑定和 Physics 创作接口。
- 尚未提供 ARM64 当前版本包；旧 x86 包不能代表 0.7.0。
- 尚未完成代码签名、SmartScreen 声誉、安装/升级/卸载、SBOM、正式崩溃上报与商业发布流水线。
- `dist` 中历史包属于可再生成的冗余产物；本轮已验证精确清理目标，但执行环境的删除策略拒绝了 `Remove-Item`，因此没有绕过安全策略强制删除。迁移时只使用上面明确列出的 `235330` ZIP。

### 下一阶段优先级

1. 在目标笔记本直接解压 `235330` ZIP，先运行 `doctor`、Studio 启停、网格拖移、FolderColor 临时目录 apply/restore 和安全模式。
2. 执行 Windows 10/11、多 DPI/多屏、睡眠唤醒与 Wallpaper Engine 兼容矩阵，并把机器、系统 build、GPU/驱动和日志 hash 写回测试报告。
3. 增加可注入的窗口 mover、OLE fake IDataObject、Studio 启停故障注入、插件目录扫描和事件连接压力测试。
4. 运行 24 小时交互 soak 与 72 小时空闲 soak；以私有内存、句柄、GDI/USER 无持续增长为放行条件。
5. 将动画宿主作为独立里程碑实现，保持第三方创作逻辑在进程外、受资源预算和版本化协议控制。
6. 完成签名、安装升级/回滚、SBOM/许可证与可复现发布流水线后，才进入 v1.0 商业正式版。

> 交接日期：2026-08-20（Asia/Shanghai）  
> 工作区：`D:\DIY_windows`  
> 主项目：`D:\DIY_windows\desktop-engine`  
> 当前源码声明版本：`0.7.0`  
> 最后一个已生成并验证过的 x64 便携包：`0.6.0`  
> 任务状态：**按用户要求停止继续开发、停止编译和运行验证，转为完整交接**

---

## 1. 最重要的结论

当前项目已经从“回收站/网页快捷方式的专用原型”演进为一个初步通用的 Windows 桌面交互引擎源码框架，核心模型已经统一为：

```text
桌面区域 Region
    + 通用动作 Provider + Parameters
    + 事件 Event
    + 动画绑定 Animation Binding
    + 可选 Physics 控制
    + 独立资源与失败边界
```

但是必须严格区分两个状态：

1. **已验证、可拿来做旧基线测试的版本是 0.6.0。**
2. **当前目录中的 0.7.0 是加入大量可靠性和 RAM 治理改动后的工作源码，尚未完成最终编译、测试、Clippy、Release 构建和迁移设备验证。**

因此，当前不能把 0.7.0 宣称为“已经发布”“已经商业可用”或“已完成笔记本版编译”。现有 `dist` 目录中的最新 x64 ZIP 是旧的 0.6.0，不包含 8 月 20 日写入的 Resource Governor、动作字节预算、隔离回收工作进程、Physics 新生命周期等全部改动。

### 1.1 当前可以认为已经具备的产品骨架

- 一个用户入口 EXE，默认打开 Studio；也能以 `run`、`validate`、`doctor`、`invoke`、`physics` 等子命令运行。
- Windows 10 1809+ / Windows 11 的 Win32 原生桌面区域与 OLE 拖放基础。
- 通用 `provider + parameters` 动作模型，不再把回收站或网页写死成唯一业务。
- 插件清单、信任白名单、命令模板、动画描述和外部进程隔离的初版协议。
- Studio 中的区域配置、样式、动作选择、布局预览拖拽、启动/停止、保存热应用、上一版回滚、安全模式和文件夹颜色入口。
- 文件夹颜色作为普通插件集成，沿用现有四套预设和七种颜色。
- 事件流和 Physics 命令接口。
- 0.7.0 源码中的 RAM、句柄、GDI/USER、动作队列、桌面表面和插件进程树治理。

### 1.2 当前不能认为已经完成的内容

- 0.7.0 没有最终通过构建和测试。
- 没有 0.7.0 x64 笔记本迁移包。
- 现有 x86 包明显落后于当前源码；没有 ARM64 包。
- 没有 24/72 小时稳定性和泄漏认证。
- 没有完整的通用动画渲染宿主；当前主要是事件、动画描述和 Physics 控制接口。
- 没有实现对任意第三方动态壁纸帧的通用“像素扭曲”。
- 没有代码签名、安装器、自动更新、崩溃转储、SmartScreen 声誉和正式发布流水线。
- 插件是受信任本地程序模型，不是恶意代码沙箱。

---

## 2. 当前版本与产物状态

| 项目 | 当前状态 | 说明 |
|---|---:|---|
| `Cargo.toml` 版本 | 0.7.0 | 当前源码工作版本 |
| Windows manifest 版本 | 0.7.0.0 | `asInvoker`、`uiAccess=false` 保持不变 |
| 配置 schema | 2 | 通用 `provider + parameters` |
| 当前源码测试定义 | 37 个 | 只是源码中存在，最后一轮改动后尚未执行 |
| 最新 x64 Release 包 | 0.6.0 | 2026-08-19 生成，早于 0.7.0 源码修改 |
| 最新 x86 包 | 旧版（约 0.3.0 阶段） | 不能代表当前功能 |
| ARM64 包 | 无 | 虽已安装 Rust target，尚未形成可交付包 |
| 0.7.0 Release EXE | 无已确认对应产物 | `target` 中 EXE 时间均早于 0.7.0 修改 |
| 代码签名 | 无 | 仍是 unsigned development build |
| Git 版本控制 | 无 | 当前工作区不是 Git 仓库，没有 commit/tag 可精确回溯 |

### 2.1 最后一个已生成的 x64 基线包

- 目录：`desktop-engine\dist\diy-desktop-engine-x64-20260819-221845`
- ZIP：`desktop-engine\dist\diy-desktop-engine-x64-20260819-221845.zip`
- 包内版本：`0.6.0`
- SHA-256：`B2F3799D61CBA4F4677E3CCDA94651E892CEE8CFD4D4506860E75E729364C892`
- 适用用途：作为 0.6.0 功能和 UI 的旧基线、迁移设备对照组。
- 不适用用途：验证 0.7.0 新增的资源治理、回收隔离、Physics 新并发/截止时间、插件扫描新上限等功能。

### 2.2 当前磁盘占用

只读核对时：

- `desktop-engine\target` 约 4.07 GB，主要是 Rust 调试/多目标中间产物。
- `desktop-engine\dist` 约 33.8 MB，包含多个历史 x64/x86 目录和 ZIP。

这些内容尚未清理。后续应先选定保留规则再删除，不能把当前唯一可运行的 0.6.0 基线一起清除。

---

## 3. 目标架构和当前实现关系

```mermaid
flowchart TD
    U["用户 / Studio / CLI / 第三方软件"] --> C["schema v2 配置与 invoke 接口"]
    C --> E["Desktop Engine 主进程"]
    E --> R["Region 窗口与 Explorer 桌面层"]
    E --> A["Action Dispatcher"]
    E --> V["Event Hub"]
    E --> P["Physics Hub"]
    E --> G["Resource Governor"]
    A --> B["内置 Provider"]
    A --> X["受信任插件子进程"]
    B --> RW["同 EXE 的隔离回收 Worker"]
    X --> FC["FolderColor.exe 内部组件"]
    G --> A
    G --> P
    G --> S["硬超限时请求安全退出桌面层"]
    V --> AN["外部动画/自动化创作者"]
    P --> AN
```

### 3.1 权限原则

当前实现遵守原定原则：

- 仍使用 `requestedExecutionLevel=asInvoker`。
- `uiAccess=false`。
- 不自动申请管理员权限。
- 不修改 UAC、UIPI、安全策略或系统权限。
- 管理员进程向普通权限引擎拖放可能被 Windows 原生 UIPI 拒绝，这是预期边界，不通过提权绕过。
- 插件继承当前用户权限；当前没有 restricted token 或 AppContainer。

---

## 4. 已完成：通用引擎核心模型

### 4.1 区域与动作已经解耦

核心配置已使用：

```json
{
  "id": "general-zone",
  "bounds": {},
  "input": "interactive",
  "action": {
    "provider": "engine.emit",
    "parameters": {}
  },
  "appearance": {},
  "animationBindings": {},
  "physics": {}
}
```

这意味着回收站、网页、Shell 路径、文件夹颜色或未来的软件适配器都只是 Provider，不应该再成为核心引擎的唯一逻辑。默认配置已经改成中性的 `engine.emit` 区域。

### 4.2 当前内置 Provider

| Provider | 用途 | 当前边界 |
|---|---|---|
| `engine.emit` | 只发布动作生命周期事件 | 最通用、无系统副作用 |
| `windows.recycle` | 通过 Windows Shell 回收文件 | 已迁移到隔离工作进程 |
| `windows.openUri` | 打开 URI | 使用系统默认关联 |
| `windows.openShell` | 打开 `shell:` 目标 | 使用 Windows Shell |
| `windows.openPath` | 打开文件或目录 | 相对路径按配置目录解析 |

第三方动作由插件清单注册，不需要修改核心动作枚举。

### 4.3 当前 CLI 入口

```text
diy-desktop-engine.exe studio --config config.json
diy-desktop-engine.exe run --config config.json
diy-desktop-engine.exe validate --config config.json
diy-desktop-engine.exe doctor --config config.json
diy-desktop-engine.exe invoke --config config.json ...
diy-desktop-engine.exe physics ...
```

另有内部命令 `internal-recycle-worker`，只供主程序启动自己的回收隔离工作进程，不是普通用户入口。

---

## 5. 已完成：动作执行器与并发隔离

主要代码：`desktop-engine\src\actions.rs`

### 5.1 已写入源码的增强

- 每个区域拥有独立动作工作线程，单个区域的动作不会直接占用 UI 消息线程。
- 插件 Provider 表改为共享 `Arc<HashMap<...>>`，不再为最多 128 个区域逐份深拷贝整张插件表。
- 动作队列同时具有：
  - 全局排队请求数量上限；
  - 单次拖放项目数量上限；
  - 单次路径 UTF-16 总字节上限；
  - 全局排队字节上限；
  - 资源受限状态下拒绝新动作；
  - RAII 预算租约，在成功、失败、取消和 panic 展开时归还许可。
- 外部插件执行时不再额外复制完整动作和路径数组。
- Windows 路径参数使用 `OsString` / 原生 UTF-16，避免非 UTF-8 路径被有损转换。
- 工作线程 panic 被捕获并转换成 `ACTION_WORKER_PANIC` 失败事件。
- 停止流程先关闭 admission、停止接收、设置 cancelled，并为尚未执行的排队请求发布取消事件。
- 非 `engine.emit` 动作事件默认只记录参数名，不记录可能含令牌或账号的参数值。

### 5.2 默认 RAM 边界

| 配置 | 默认值 |
|---|---:|
| `reliability.actionQueueCapacity` | 64 请求 |
| `reliability.maxDropItems` | 512 项 |
| `reliability.maxDropPathBytes` | 4 MiB |
| `reliability.actionQueueMemoryBytes` | 32 MiB |

### 5.3 尚未完全解决

- 每区域独立线程在 128 区域时仍可能创建大量线程；虽然栈已缩小到 256 KiB，但生产版仍应评估固定执行器池或轻量任务调度器。
- `ActionWorker::stop()` 最终仍执行无总截止时间的 `join()`。回收站和普通外部插件已具备终止机制，但 `ShellExecuteW` 类系统调用若极端卡住，仍可能拖延关闭。
- 当前缺少全局插件执行并发许可。每个插件动作 Job 都有自己的 256 MiB 上限，但多个区域同时启动多个 Job 时，子进程聚合内存可能远高于笔记本能承受的范围。
- 当前没有插件 CPU hard cap。

---

## 6. 已完成：回收站可靠性重构

主要代码：`desktop-engine\src\actions.rs`、`desktop-engine\src\platform\windows.rs`

### 6.1 已写入源码

- `windows.recycle` 不再直接让区域工作线程执行可能长期卡住的 `IFileOperation`。
- 主 EXE 以隐藏子进程方式启动自身的 `internal-recycle-worker`。
- 路径通过有界二进制 UTF-16 stdin 协议传递：
  - 不把路径放入命令行；
  - 保留 Windows 非 UTF-8/本地化路径；
  - 检查 magic、项目数、单路径长度、总请求大小和尾部多余数据。
- 回收工作进程进入 Job Object；引擎取消或超时后关闭 Job，终止该进程树。
- 默认回收超时 120 秒。
- stderr 读取限制为 64 KiB。
- Shell 回收使用静默/无确认/无错误 UI 选项，并检查 `GetAnyOperationsAborted`。
- 拖放数据提取失败时不再错误提交空路径动作。
- 通用拖放反馈从未经保证的 `MOVE` 改为保守 `COPY`，避免源程序误判引擎已经同步完成移动。

### 6.2 仍需完成

- 增加逐项目进度、逐项目错误和“部分成功”结果；当前主要是整个请求成功/失败/aborted。
- 建立真实存储矩阵：本地 NTFS、ReFS（如适用）、U 盘、网络路径、OneDrive/云占位符、锁定文件、只读介质、超长路径、重复路径、父子路径同时拖入。
- 测试 Explorer 崩溃/重启、回收站被禁用、卷不支持回收和用户取消 UI 等异常。
- 把回收子进程纳入全局插件/辅助进程并发与聚合 RAM 预算。

---

## 7. 已完成：Resource Governor 与内存回收策略

主要代码：`desktop-engine\src\resources.rs`、`desktop-engine\src\config.rs`

这里的“内存回收”采用资源生命周期、上限、拒绝、降级和安全退出，而不是周期调用 `EmptyWorkingSet`。这是正确方向：强制驱逐工作集不会释放逻辑所有权，反而常常增加笔记本硬缺页、磁盘活动和功耗。

### 7.1 已写入源码的持续采样

默认每 5 秒采集：

- Working Set；
- Peak Working Set；
- Private Bytes；
- Pagefile Usage；
- 进程 Handle 数；
- GDI 对象数；
- USER 对象数；
- Windows `LowMemoryResourceNotification`。

资源监控线程：

- 使用 256 KiB 栈；
- 可通过 channel 立即唤醒停止；
- `Drop`/`shutdown` 会 join；
- 低内存通知 HANDLE 使用 RAII 关闭。

### 7.2 当前策略

| 策略 | 默认值/行为 |
|---|---|
| 软 Private Bytes | 192 MiB |
| 硬 Private Bytes | 384 MiB |
| Handle 上限 | 4096 |
| GDI 上限 | 2048 |
| USER 上限 | 2048 |
| 连续软超限 | 3 个样本后 constrained |
| 系统低内存 | 立即 constrained |
| 恢复 | 连续 6 个样本低于软阈值 80% |
| 连续硬超限 | 默认 3 个样本 |
| 自动安全模式 | 请求主线程 `WM_QUIT`，销毁桌面层并回到未运行本软件的桌面状态 |

### 7.3 受限状态联动

- 新动作被拒绝，防止继续扩大队列和子进程压力。
- Physics 有效 tick 减半，最低 15 Hz。
- 发布 `engine.resource-constrained`、`engine.resource-recovered`、`engine.health` 和硬限制错误事件。

### 7.4 已写入源码的其他内存边界

- 配置文件声明最大 1 MiB。
- 单区域动作参数最大 64 KiB。
- 单区域动画绑定最多 128 项、总计最大 64 KiB。
- 事件队列和事件大小有界。
- 动作队列字节有界。
- Layered window 创建前检查全部区域总表面像素，默认最大 64 MP。
- `physicsBodies × tickHz` 检查总窗口更新预算，默认最大 7680 次/秒。
- 插件候选、已加载插件、警告条数、警告总字节、动作和动画数量有界。

### 7.5 Resource Governor 仍有的关键缺口

1. **只监控父进程。** 当前父进程 Private Bytes 不包括全部插件子进程的聚合内存。
2. **没有全局子进程并发/聚合 RAM 上限。** 这是笔记本优化的 P0 项。
3. **启动较晚。** 插件发现、配置解析、部分窗口/工作器创建阶段的峰值不完全受 Governor 保护。
4. **配置读取仍有 TOCTOU 分配窗口。** 当前先检查 metadata，再 `fs::read`；文件若在两步之间被替换或增长，仍可能先分配超大缓冲。应改为 `File::take(MAX+1)` 的单次有界读取。
5. **阈值之间缺少组合约束。** 例如队列可配 256 MiB、硬阈值却可配 64 MiB；单字段合法，组合必然触发退出。
6. **没有趋势检测。** 尚未判断 Private Bytes、Handle、GDI/USER 的持续增长斜率。
7. **部分 Win32 采样失败区分不足。** `GetGuiResources=0` 不能区分真实为零与调用失败；低内存通知创建/查询失败没有充分可观测性。
8. **动作字节估算是近似值。** 没有精确包含 `Vec`、`PathBuf`、channel 节点和 allocator 对齐成本，应留安全余量。
9. **回收协议有短时双份/多份载荷。** 默认 4 MiB 可控，但若配置放宽到 64 MiB，父子进程编码/解码峰值明显。
10. **安全退出仍依赖主线程可响应。** `PostThreadMessageW` 失败或主线程卡死时缺少外部 watchdog 的最终兜底。

---

## 8. 已完成：插件体系与文件夹颜色

主要代码与资源：

- `desktop-engine\src\plugins.rs`
- `desktop-engine\plugins\folder-color`
- `desktop-engine\plugins\example-basic`

### 8.1 插件发现和信任

已写入源码：

- manifest 最大 256 KiB，并使用有界读取。
- 候选插件目录最多保留 256 个。
- 最终最多加载 32 个插件。
- 警告最多 128 条、总字节最多 64 KiB。
- 每个插件动作和动画各最多 128 项。
- 相对插件目录按配置目录解析，不再回退到进程当前工作目录。
- 扫描顺序确定化。
- 重复插件 ID 的所有副本都隔离。
- 跨插件动作 ID 冲突时不再按不稳定目录顺序静默覆盖。
- 只有 `trustedPluginIds` 中的插件动作进入可执行表。
- 插件路径、动作命名空间、参数模板和资源路径有校验。
- 外部动作通过直接参数数组启动，不经过 Shell 字符串拼接。

### 8.2 Job Object

每个外部动作进程树当前配置：

- `KILL_ON_JOB_CLOSE`；
- `DIE_ON_UNHANDLED_EXCEPTION`；
- `ACTIVE_PROCESS` 限制；
- `JOB_MEMORY` 限制；
- 默认 256 MiB；
- 默认最多 8 个活动进程。

### 8.3 文件夹颜色

- 文件夹颜色已经作为普通受信任插件接入 Studio 和动作注册表。
- 保留现有预设：`classic`、`dark`、`pastel`、`vivid`。
- 保留现有颜色：蓝、灰、绿、橙、紫、红、黄。
- 支持 apply 和 restore。
- Studio 已有预设、启用颜色、颜色顺序和目录应用/恢复的页面逻辑。
- 三步设置写入失败时，Studio 有补偿回滚逻辑。

### 8.4 必须明确的“单 EXE”边界

目前实现的是“用户只需要启动一个主 EXE”。文件夹颜色仍依赖包内的：

```text
plugins\folder-color\FolderColor.exe
```

它由主 EXE 作为内部插件组件调用，用户不需要单独运行，但这不是物理意义上的单文件二进制。如果产品要求分发目录里也只能出现一个 EXE，需要进一步选择：

1. 把 FolderColor 逻辑迁入主 Rust 进程或内部子命令；或
2. 把组件作为资源嵌入主 EXE，运行时验证哈希后解压到受控版本目录；或
3. 保留当前组件化设计，并把“单一用户入口”作为正式产品定义。

推荐第 3 种，隔离性和维护性更好。

### 8.5 插件安全仍未商业闭环

- 信任目前主要依据配置中的插件 ID，没有发布者签名验证。
- manifest 与 EXE 没有强制哈希绑定。
- 没有 restricted token、AppContainer 或权限能力沙箱。
- `command-template-v1` 主要依赖退出码，缺少通用结构化结果、进度、取消确认和部分成功协议。
- Job 仍在 `spawn()` 后 `AssignProcessToJobObject`，存在极短的绑定前子进程逃逸竞态。
- 没有 CPU rate hard cap。

---

## 9. 已完成：Studio、热修改与回滚框架

主要代码：`desktop-engine\src\studio.rs`

### 9.1 GUI 当前具备

- 一个 EXE 默认进入 Studio。
- 区域列表、增删和选择。
- ID、名称、输入模式、Provider 和参数编辑。
- 坐标单位、X/Y/宽/高、工作区选项。
- 背景、边框、激活颜色、透明度和边框宽度。
- 布局预览中的区域拖拽；拖动后回写 X/Y，保存后持久化。
- 原始 JSON 查看和应用。
- 启动、停止、校验、保存并热应用、上一版回滚、Windows 安全模式。
- 文件夹颜色预设/顺序/启用色/应用/恢复。

### 9.2 后端事务增强

- Studio 修改操作有进程内 guard 和跨进程命名互斥，减少多个 Studio 交叉修改同一配置。
- HTTP 请求有总读取截止时间和写超时，降低 slowloris 占满线程风险。
- 启动引擎使用每次启动唯一的 Windows ready event。
- 候选进程 15 秒内未就绪会被终止并等待，不应遗留慢启动孤儿。
- 保存失败时恢复旧配置。
- 新配置无法启动时恢复旧配置并尝试重启旧引擎。
- 回滚版本启动失败时恢复刚才的 current 配置；成功回滚后交换 current/previous，支持反向回滚。
- 文件夹颜色三步设置失败时执行补偿写回。
- 当前不可用 Provider 应在前端保留为“不可用但保持原值”的选项，避免用户只改布局时把 Provider 清空。

### 9.3 尚未完成

- 当前所谓热修改本质上仍是受控进程重启和 ready 握手，不是所有组件原地无缝重载。
- 只有 `config.json.previous` 一层通用快照；缺少不可变的“安装时安全基线/最后已知良好版本”版本库、哈希和迁移记录。
- “Windows 安全模式”当前主要指停止本引擎的桌面窗口和动作，回到未运行软件的桌面；它不是修改 Windows 系统安全策略。
- FolderColor 设置是三次操作加补偿，不是真正的插件端单事务提交。应增加一个原子的 `settings-set` 命令。
- GUI 尚未完成键盘全路径、屏幕阅读器、高对比度、减少动画、完整缩放和本地化认证。
- 尚未验证多个浏览器标签、多 Studio 进程、浏览器崩溃、系统睡眠/唤醒后的事务状态。

---

## 10. 已完成：事件系统

主要代码：`desktop-engine\src\events.rs`

### 10.1 已写入源码

- 本机 JSONL 事件流。
- 有界事件队列、单事件字节上限和日志轮换。
- 慢客户端不会直接阻塞桌面 UI；客户端槽位满时会淘汰旧连接。
- 退出时最终事件会尝试广播并写入日志。
- Event worker 使用缩小线程栈并支持显式 shutdown/join。
- 动作参数默认脱敏：除 `engine.emit` 外主要记录参数名而不是值。

### 10.2 尚未完成

- 事件端口仍是回环 TCP。回环地址不是 Windows 用户级安全边界；同机其他账户/进程可能连接、占槽或读取元数据。
- 推荐改为带当前用户 ACL 的 Named Pipe；如果继续 TCP，至少要加入随机 token 握手、空闲心跳、总连接截止时间和客户端身份策略。
- 日志 worker 退出时可能同步清空并刷盘最多约 32 MiB 队列；磁盘极慢时仍可能拖延热重载/退出。
- 缺少事件 schema 的兼容版本协商、订阅过滤、丢弃摘要和可持久化 offset。

---

## 11. 已完成：Physics 基础与桌面窗口性能

主要代码：`desktop-engine\src\physics.rs`

### 11.1 已写入源码

- Physics 命令协议版本 1。
- 独立随机 token 和运行描述文件。
- 运行描述文件最大 4 KiB，并采用临时文件加原子替换。
- 描述文件包含 host、PID、端口和 token；CLI 应校验 PID/host 与 `{ok:false}`。
- 最多 8 个命令客户端。
- 命令最大 16 KiB。
- 每个命令有总读取、排队、执行/响应截止时间和 request ID。
- 每 tick 最多处理 32 条命令，避免命令洪水让窗口更新饿死。
- listener/simulation 启动失败时清理 descriptor、停止并 join 已启动线程。
- `PhysicsHub::Drop` 清理线程和运行描述文件。
- 静止实体不再每 tick 调用 `SetWindowPos`。
- 阻尼按实际 `dt` 和 60 Hz 参考换算，降频后每秒阻尼更一致。
- 资源受限时 tick 减半。
- 显示器/DPI 布局变化通过 epoch 同步实体位置，降低 Physics 立即把窗口拉回旧坐标的问题。
- teleport 先做边界限制，再返回实际位置。

### 11.2 当前 Physics 的真实能力

它现在更接近“桌面区域窗口的基础 2D 运动控制层”，能够支持：

- impulse；
- teleport；
- reset；
- gravity；
- damping；
- restitution；
- 基于矩形边界的简单运动。

它还不是完整商业物理引擎，也不是壁纸渲染引擎。

### 11.3 尚未完成

- 碰撞边界主要基于虚拟屏幕外接矩形，多显示器之间的空洞、不同工作区和任务栏区域仍需精确处理。
- 缺少区域之间的碰撞、约束、关节、触发器、粒子、连续碰撞检测和稳定求解器。
- 缺少对窗口移动 API 的可注入 mock，因此显示热插拔、静止不移动等逻辑难以做稳定单元测试。
- 缺少高频命令公平性、过期命令状态机、客户端断线和 token 攻击压力测试。
- 当前运行描述文件和本机 TCP token 不是强用户隔离，应与事件系统一起迁移到 ACL Named Pipe。

---

## 12. 动画和 Wallpaper Engine：当前可行性边界

### 12.1 已具备的接口基础

- 插件 manifest 可声明动画描述。
- Region 有 `animationBindings`。
- 事件系统能发布 queued/started/succeeded/failed、drag/hover 等生命周期。
- Physics 能让外部创作者控制区域位置和速度。
- 独立透明桌面层可以绘制自己的动画，不要求修改 UAC/UIPI。

### 12.2 尚未实现的关键部分

- 没有统一动画渲染宿主和稳定 ABI/API。
- 没有 GPU 后端、帧调度、纹理/粒子资源预算、设备丢失恢复和全屏暂停。
- 没有用户动画包的版本、签名、权限、依赖和资源配额协议。
- 没有将命中区域、Physics body、动画实例和桌面输入完整连接起来。
- 没有动画编辑器、预览沙箱、调试覆盖层和性能分析工具。

### 12.3 关于“扭曲第三方壁纸”

对于 Windows 静态壁纸，可以由本软件自己读取壁纸图像并在自己的透明/合成层上模拟扭曲效果，但要处理多屏裁切、填充模式、DPI、HDR 和壁纸更换。

对于 Wallpaper Engine 或任意第三方动态壁纸，Windows 没有一个统一、稳定、受支持的 API 让本软件获取并改写对方每一帧。通用兼容方案应该定义为：

1. 本软件在 Explorer 桌面层上绘制独立透明特效；
2. 使用透明、折射感、位移贴图近似或背景采样能力；
3. 如果第三方壁纸程序提供官方 SDK/插件接口，再做专用适配器；
4. 不进行 DLL 注入、进程内 Hook 或绕过权限的帧窃取。

因此，“完全兼容第三方壁纸”可以合理定义为不破坏其运行、能在其上层交互和显示特效；不能承诺对所有第三方动态壁纸进行真实底层像素扭曲。

---

## 13. Windows 桌面兼容层已完成和未完成

主要代码：`desktop-engine\src\platform\windows.rs`

### 13.1 已写入源码

- Per-Monitor V2 DPI manifest。
- Windows 10 1809 最低基线声明。
- Explorer/WorkerW 桌面层锚定与 TaskbarCreated 处理。
- 多显示器、主屏、设备选择器和工作区坐标。
- DPI、显示器、工作区变化后的布局刷新和防抖。
- OLE DropTarget 注册和退出时 `RevokeDragDrop`。
- DropTarget 在 `OleUninitialize` 之前释放。
- Win32 mutex/event 使用 RAII HANDLE。
- 坐标计算使用安全/饱和运算，降低极值溢出。
- Layered window 总像素预算。
- opacity=0 的交互区域配置限制，避免不可见窗口截获输入。

### 13.2 尚未完成认证

- Windows 10 1809、21H2、22H2 和 Windows 11 多版本真机矩阵。
- 单屏、多屏、负坐标、横竖屏混合、100%–300% DPI、HDR。
- Explorer 重启、任务栏重启、虚拟桌面切换、锁屏、RDP、睡眠/休眠唤醒。
- Wallpaper Engine 静态/动态、多 GPU、全屏暂停和 GPU reset。
- OLE 的恶意/损坏 `IDataObject`、超长路径和巨大拖放批次模糊测试。
- 高完整性源进程到普通权限引擎的预期 UIPI 行为文档化和 UI 提示。

---

## 14. 当前源码验证状态与最后一次编译情况

### 14.1 已知历史验证

- 0.4.0 的旧验证报告记录了 20/20 测试、x64 Release 冒烟和 30 秒 RAM/Handle 采样。
- 0.6.0 生成了当前最新 x64 包，包内 `BUILD-INFO.json` 写明 `package-validate-passed`。
- 0.7.0 开发中较早的中间快照曾完成 `cargo check`，测试数量也曾从 26 增加到 29。

### 14.2 当前工作源码的真实状态

- 后续又加入了 Physics 命令状态机、descriptor 原子替换、插件扫描重构等代码。
- 最后一轮组合验证曾在一个中间状态暴露 Studio HTML 引用、Physics 结构初始化、插件借用等不完整重构问题。
- 当前文件随后又出现了对应收口修改：Studio 已重新引用内嵌 `_LEGACY_STUDIO_HTML`，Physics 初始化字段和 descriptor 原子替换代码存在，插件扫描也继续重构。
- **但按用户停止任务的要求，没有在这些最后修改后重新执行编译。**

因此当前不能断言“源码仍然编译失败”，也不能断言“已经编译通过”。正确状态是：

> **0.7.0 当前源码构建状态未知，必须由下一接手者从干净的格式化/检查/测试链重新确认。**

### 14.3 文档状态

- `docs\RELEASE_NOTES_0.7.0.md` 已写入本轮目标和改动。
- `docs\RAM_OPTIMIZATION.md` 已更新资源治理思路。
- `docs\COMMERCIAL_READINESS.md` 已更新部分商业门槛。
- `docs\VALIDATION_REPORT.md` 仍标记为 v0.4.0，不能代表当前源码。
- README 当前写为 0.7.0，但在没有 0.7.0 包的情况下容易被误读；发布前必须同步版本状态说明。

---

## 15. 当前最高优先级问题清单

### P0：恢复可交付构建前必须完成

1. **冻结当前源码快照并建立版本控制。**
2. **确认没有后台进程继续修改源码。** 当前文件在本轮末尾仍有连续修改时间，下一步必须先做源码哈希快照。
3. 执行 `cargo fmt --check`、`cargo check --locked`、37 个测试和 Clippy。
4. 修复所有编译错误、warning-as-error 和失败测试。
5. 完成 x64 Release 构建和默认配置验证。
6. 运行 Studio、engine ready handshake、保存/失败恢复、双向回滚、安全模式的真实集成测试。
7. 运行默认区域、回收 worker、FolderColor、Physics、Resource Governor 的集成测试。
8. 更新 `VALIDATION_REPORT.md` 后才生成 0.7.0 ZIP。

### P0：商业可靠性核心缺口

1. 全局插件/辅助进程并发上限。
2. 全部插件子进程聚合 RAM/CPU 预算和遥测。
3. 使用 `STARTUPINFOEXW + PROC_THREAD_ATTRIBUTE_JOB_LIST` 在创建进程时直接加入 Job，消除 spawn→assign 逃逸窗口。
4. 为 `ShellExecuteW` 类内置动作建立可终止隔离边界，避免动作线程永久 join。
5. Resource Governor 的外部 watchdog 或可靠监督机制，处理主线程完全卡死。
6. 配置使用真正有界读取，消除 metadata/`fs::read` TOCTOU。
7. 事件和 Physics IPC 迁移到当前用户 ACL 的 Named Pipe，或补齐认证。
8. 建立不可变 last-known-good 配置、版本、hash 和迁移机制，不只是一层 `.previous`。

### P1：正式 RC 前完成

1. Resource Governor 状态机做纯函数化和故障注入测试。
2. Physics command 状态机、deadline、公平性和显示器同步测试。
3. OLE Drop 的 fake `IDataObject` 测试。
4. Studio slowloris、写超时、双 Studio、候选超时和失败回滚测试。
5. 插件百万目录项扫描时间上限、候选裁剪和启动峰值内存测试。
6. FolderColor 插件端原子 `settings-set`。
7. 事件退出刷盘总截止时间。
8. 配置预算之间的交叉约束。
9. 结构化插件结果、错误码、进度和取消确认协议。

### P2：商业发行和生态

1. 动画渲染宿主和插件 SDK。
2. GPU 资源配额、设备丢失、降帧和全屏暂停。
3. 安装/升级/卸载/配置保留。
4. EV/组织签名、时间戳、SmartScreen 和依赖/SBOM。
5. 崩溃转储、诊断导出、隐私删除和用户同意。
6. x64/x86/ARM64 支持策略与真实设备矩阵。
7. 24/72 小时 soak 和自动判定门禁。

---

## 16. 详细后续开发步骤

以下步骤按依赖顺序排列。不要跳过阶段直接打包。

### 阶段 0：冻结和可追溯性（预计 0.5 天）

#### 操作

1. 确认没有 `cargo`、编辑器自动任务或旧代理继续写入 `desktop-engine\src`。
2. 记录所有源码文件 SHA-256、大小和修改时间。
3. 初始化 Git 仓库；第一次提交保留当前原样，不要先格式化后再提交。
4. 建立标签，例如 `handoff-2026-08-20-unverified`。
5. 将当前 0.6.0 ZIP 作为外部基线记录 SHA-256，不把大量 `target` 和历史 `dist` 提交到 Git。

#### 退出条件

- 任意后续失败都能回到交接时原始文件。
- 有一个明确 commit/tag 和源码哈希清单。

### 阶段 1：恢复干净构建（预计 0.5–1 天）

#### 建议命令

```powershell
Set-Location 'D:\DIY_windows\desktop-engine'
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

#### 重点检查

- `studio.rs` 内嵌 HTML 是否只有一个事实来源；建议最终拆成 `src\studio.html`，但必须在同一个 commit 中添加文件和 `include_str!`，不能留下半迁移状态。
- Physics `QueuedCommand` 的 `request_id/deadline/state` 是否所有构造路径一致。
- descriptor 临时文件在成功、失败、panic 和退出时是否清理。
- 插件扫描计数 map 使用拥有所有权的 `String`，避免借用后移动冲突。
- 所有新 Win32 API 的 feature、返回值和 HANDLE 生命周期。
- `cargo fmt` 不应掩盖功能更改；格式化单独提交。

#### 退出条件

- fmt check 通过。
- check 通过。
- 37/37（或届时新增后的全部）测试通过。
- Clippy `-D warnings` 零警告。
- 结果和工具链版本写入新的验证报告。

### 阶段 2：补齐 P0 资源与进程治理（预计 2–4 天）

#### 2.1 全局插件许可

- 增加全局 `PluginExecutionBudget`。
- 默认最大同时运行 4 个插件/辅助进程，低内存状态降为 1 或 0。
- 按请求持有 RAII permit；进程完全退出并 join reader 后归还。
- 回收 worker 也消耗同一类许可，或单独保留 1 个紧急配额。

#### 2.2 聚合资源预算

- 每个 Job 保留单任务上限。
- Resource Governor 查询所有活动 Job 的 accounting/peak memory。
- 增加所有插件 Job 聚合软/硬上限。
- 记录 provider、requestId、PID、peakJobMemory、CPU time、exit reason。
- 资源事件只发摘要，避免遥测本身放大内存。

#### 2.3 创建时进入 Job

- 使用 `CreateProcessW`、`STARTUPINFOEXW`、`PROC_THREAD_ATTRIBUTE_JOB_LIST`。
- 或先 `CREATE_SUSPENDED`，成功 Assign 后 Resume；首选 attribute job list。
- 所有失败分支必须关闭 process/thread/job/attribute-list HANDLE。
- 写一个尝试立即创建后代的测试插件，证明后代无法逃逸。

#### 2.4 CPU 限制

- 增加可配置 Job CPU hard cap。
- 结合墙钟超时，而不是只依赖 CPU cap。
- 默认值要按交互延迟和笔记本电池测试决定，不应盲目过低。

#### 2.5 真正有界读取

- 配置与所有本地协议统一采用 `File::take(max+1)` / 限量 reader。
- 读取后若超过 max 立即拒绝，不依赖 metadata。
- 测试文件增长、替换、稀疏文件和并发写入。

#### 退出条件

- 恶意插件不能在 Job 绑定前逃逸。
- 并发插件聚合 RAM 和 CPU 在配置硬边界内。
- 超大/竞态配置不会先分配无界内存。
- 主进程和所有子进程退出后无残留。

### 阶段 3：可靠启停、事务和 IPC（预计 2–3 天）

#### 3.1 运行状态机

定义并持久化：

```text
Stopped -> Starting -> Ready -> Stopping -> Stopped
                  \-> Failed
```

runtime descriptor 至少包含：

- PID；
- process start time；
- config hash；
- state；
- ready timestamp；
- engine version；
- shutdown endpoint/event 名称。

Studio 必须只终止自己启动且 PID + start time 匹配的候选进程。

#### 3.2 配置版本库

- `current`：当前编辑配置。
- `last-known-good`：完成 ready + 最小健康窗口后确认。
- `previous`：上一个用户版本。
- `factory-safe`：安装时不可变的中性 `engine.emit` 配置。
- 每个版本带 schema、engine version、SHA-256 和迁移状态。

恢复顺序应明确为：候选失败 → last-known-good → factory-safe → 停止引擎回到原生 Windows。

#### 3.3 IPC

- Studio、Event、Physics 优先统一到当前用户 SID ACL 的 Named Pipe。
- 每个协议保留 version、requestId、最大消息、总 deadline、idle timeout。
- 严禁把控制 token 广播到未认证事件流。
- 客户端槽位、公平性和退出要有压力测试。

#### 退出条件

- 慢连接不能永久占住 worker。
- 两个 Studio 不能交叉破坏配置。
- 启动超时无孤儿进程。
- current、last-known-good、factory-safe 的恢复行为可自动验证。

### 阶段 4：Windows 桌面与 Physics 正确性（预计 2–4 天）

#### 4.1 抽象 Windows mover/layout

- 把 `SetWindowPos`、`GetWindowRect`、显示器/work-area 查询抽象为 trait。
- 单元测试静止实体 0 次移动、1 像素以下抖动、显示器 epoch 同步和安全边界。

#### 4.2 多显示器真实边界

- 不只使用虚拟桌面外接矩形。
- 基于每个显示器矩形/工作区构建可用空间集合。
- 明确实体跨屏、进入屏幕空洞、任务栏、不同 DPI 和旋转屏的行为。

#### 4.3 OLE Drop

- 对提取过程边读边累计 UTF-16 字节预算。
- fake `IDataObject` 覆盖无效 medium、超长路径、项目数欺骗、重复项和部分读取失败。
- 明确 COPY/LINK/NONE 语义；异步动作不能向源端承诺已完成 MOVE。

#### 退出条件

- 显示热插拔和 DPI 切换后 Physics 不把窗口拉回旧位置。
- 静止 128 区域不会产生高频 `SetWindowPos`。
- 恶意拖放对象不会产生无界 RAM、空动作或错误 MOVE。

### 阶段 5：Studio 与文件夹颜色事务（预计 1–2 天）

- 把 Studio HTML 拆成独立文件并加入资源构建检查。
- 添加浏览器端回归：拖拽区域、Provider 不可用保值、raw JSON、启动按钮状态。
- 添加后端集成：slowloris、写超时、双 Studio、保存失败、候选失败、反向回滚。
- FolderColor 增加单次原子 `settings-set`，后端返回新 snapshot。
- 补充路径选择器和危险操作确认，但不改变权限。
- 增加高对比度、键盘、屏幕阅读器、200%/300% 缩放。

#### 退出条件

- 浏览器刷新/崩溃不改变引擎状态。
- 文件夹颜色设置不会部分提交。
- 只改布局不会丢失不可用 Provider/参数。

### 阶段 6：动画宿主 MVP（预计 1–3 周，独立里程碑）

#### 建议边界

动画插件不能在核心进程加载任意 DLL。推荐独立 `Animation Host` 进程，通过版本化 IPC 接收：

- region bounds；
- input/drag/click 事件；
- action lifecycle；
- Physics transform；
- wallpaper/display metadata；
- frame budget 和 visibility/fullscreen 状态。

#### 最小 API

```text
onLoad(context)
onEvent(event)
onPhysicsStep(state, dt)
render(frameContext)
onDeviceLost()
onSuspend()/onResume()
onUnload()
```

#### 资源规则

- 每动画包 CPU/GPU/RAM 上限。
- 纹理尺寸、粒子数、帧率、shader 时长和 IPC 消息上限。
- 电池模式、系统低内存、全屏应用时自动降帧/暂停。
- 渲染进程崩溃只移除动画层，不影响 Explorer、动作和其他插件。

#### 用户创作接口

- manifest + schema；
- 示例包；
- 本地预览沙箱；
- 热重载；
- 错误 overlay；
- 性能 HUD；
- 版本/能力声明；
- 安装前权限和资源提示。

#### 退出条件

- 一个示例黑洞、粒子吸附或波纹动画可以只依赖公开接口实现。
- 删除示例后，核心仍是通用引擎，没有黑洞专用代码。
- Wallpaper Engine 运行时不被注入或修改，动画层可独立启停。

### 阶段 7：自动化测试与长期稳定性（预计 1–2 周并持续）

#### 单元/集成必须新增

- Resource Governor 状态转移、恢复、采样失败、PostThreadMessage 失败。
- ActionBudget 高并发 reserve/release、panic、取消和 queue full。
- 回收协议损坏、截断、超限、取消、超时和 partial abort。
- Studio slowloris、启动超时、旧配置恢复、双向回滚、双 Studio。
- Physics 慢客户端、命令过期、每 tick 上限、公平性、descriptor 清理。
- 插件重复 ID、跨动作 ID、百万候选模拟、CWD 隔离、warning cap。
- OLE Drop 假对象和字节预算。
- Handle/GDI/USER 反复启动停止基线。

#### 运行矩阵

1. 30 分钟开发 smoke。
2. 8 小时高强度动作/Physics/显示变化。
3. 24 小时综合 soak。
4. 72 小时空闲与周期活动 soak。

#### 自动失败阈值示例

- 稳态 Private Bytes 无持续单调增长；使用线性回归斜率而非只看首尾。
- Handle/GDI/USER 在循环后回到基线容差。
- 无残留引擎、插件或回收 worker。
- P95 UI 消息延迟和动作排队延迟在目标内。
- 电池模式 CPU/GPU 和唤醒频率符合预算。

### 阶段 8：设备兼容认证（预计 1–2 周）

#### Windows/架构

- Windows 10 1809 最低基线真机或 VM。
- Windows 10 21H2/22H2。
- Windows 11 当前受支持版本。
- x64 主目标。
- 决定是否继续支持 x86；若支持，重新构建和完整测试，不复用旧包。
- ARM64 原生设备运行，不只交叉编译。

#### 笔记本

- 8 GB / 16 GB / 32 GB RAM。
- 核显、独显、混合显卡。
- 插电/电池/节能模式。
- 睡眠、休眠、Modern Standby、合盖、外接屏拔插。
- 60/120/144/240 Hz 屏幕。

#### 桌面环境

- Windows 静态壁纸、幻灯片。
- Wallpaper Engine 静态和动态场景。
- 单屏、多屏、负坐标、竖屏、混合 DPI、HDR。
- Explorer 重启、GPU reset、全屏游戏/视频。

#### 退出条件

- 每个目标都有机器、系统 build、GPU/驱动、显示/DPI、测试结果和日志哈希。
- 所有 P0/P1 缺陷关闭或有明确不支持声明。

### 阶段 9：打包与商业发布（预计 1–2 周）

- 更新版本、README、Release Notes、Validation Report 和兼容矩阵。
- 构建 x64 0.7.x Release。
- 包内执行 validate、doctor、smoke。
- 生成逐文件 SHA-256 和 ZIP SHA-256。
- 清理旧 `dist`，只保留明确基线、RC 和正式版。
- 建立安装/升级/卸载和配置保留策略。
- 代码签名、时间戳、SmartScreen、SBOM、依赖许可证和漏洞扫描。
- 崩溃转储、诊断导出和隐私数据删除。

#### 退出条件

- 同一个 commit/tag 能可复现地产生已签名包。
- 包、符号、SBOM、hash、测试报告和发布说明一一对应。
- 迁移设备只需一个明确入口；内部组件不要求用户手动运行 CMD。

---

## 17. 下一接手者的首日操作清单

### 上午：只恢复确定性

1. 确认所有后台写入停止。
2. 初始化 Git 并提交原始交接快照。
3. 记录工具链：当前观察到 `rustc 1.92.0`、`cargo 1.92.0`。
4. 运行 fmt/check/test/clippy，不立即做大规模架构重写。
5. 每个编译问题单独修复、单独提交。

### 下午：建立 0.7.0 RC 基线

1. 运行默认 config validate/doctor。
2. 构建 x64 Release。
3. 做 30 秒/5 分钟 smoke。
4. 测 Studio ready/stop/save/failure rollback。
5. 测 Physics snapshot/impulse/teleport/reset。
6. 测 FolderColor 的测试目录 apply/restore。
7. 测回收站只使用可丢弃临时文件。
8. 更新验证报告，但只有全部通过后才生成 RC ZIP。

---

## 18. 建议的发布门禁命令

```powershell
Set-Location 'D:\DIY_windows\desktop-engine'

cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings

powershell -ExecutionPolicy Bypass -File '.\scripts\build-portable.ps1' -Architecture x64
```

构建脚本当前支持 `x64`、`x86`、`arm64`，但 ARM64 交叉编译不能代替 ARM64 真机运行。每次打包后必须读取包内 `BUILD-INFO.json`，确认版本不是旧的 0.6.0，并核对 ZIP SHA-256。

---

## 19. 推荐的 v1.0 商业验收定义

不考虑 UI 美术和签名本身，v1.0 核心至少满足：

1. 通用 Region/Provider/Event/Physics/Animation API 有稳定版本和兼容策略。
2. 任一插件、动画、回收操作、慢客户端或坏配置都不能拖死核心或破坏 Explorer。
3. 新配置失败能自动恢复 last-known-good；再失败则加载 factory-safe；最终能停止全部本软件桌面层。
4. 父进程和全部子进程有聚合 RAM、CPU、进程数、队列、消息、纹理和窗口表面预算。
5. 24/72 小时无持续 RAM/Handle/GDI/USER 增长。
6. Windows 10/11 x64 真机矩阵通过；若声明 x86/ARM64，也必须单独通过。
7. Explorer 重启、显示热插拔、DPI、睡眠唤醒、GPU reset 和 Wallpaper Engine 不造成不可恢复桌面状态。
8. 插件和动画的信任、签名/hash、能力、取消、更新和诊断模型明确。
9. 用户只操作统一入口，不手动运行内部 CMD/EXE。
10. 所有发布结论都有对应 commit、二进制 hash、测试报告和设备记录。

---

## 20. 文件导航

| 文件/目录 | 作用 |
|---|---|
| `desktop-engine\Cargo.toml` | 版本、依赖和 Win32 features |
| `desktop-engine\src\config.rs` | schema、默认值和严格校验 |
| `desktop-engine\src\actions.rs` | 动作队列、Provider、Job、回收 worker |
| `desktop-engine\src\events.rs` | 事件流与日志 |
| `desktop-engine\src\plugins.rs` | 插件发现、清单、信任和动作注册 |
| `desktop-engine\src\physics.rs` | Physics IPC、模拟和 descriptor |
| `desktop-engine\src\resources.rs` | Resource Governor |
| `desktop-engine\src\studio.rs` | Studio HTTP、事务、GUI HTML |
| `desktop-engine\src\platform\windows.rs` | Win32 窗口、桌面锚定、OLE、DPI、主循环 |
| `desktop-engine\config\default.json` | 当前默认配置 |
| `desktop-engine\plugins\folder-color` | 文件夹颜色内部插件和预设 |
| `desktop-engine\examples` | 回收、网页、文件夹颜色、Physics 示例 |
| `desktop-engine\scripts\build-portable.ps1` | x64/x86/ARM64 便携包构建 |
| `desktop-engine\scripts\measure-memory.ps1` | 当前短时内存采样工具，仍需增强 |
| `desktop-engine\docs\RELEASE_NOTES_0.7.0.md` | 0.7.0 目标改动摘要 |
| `desktop-engine\docs\COMMERCIAL_READINESS.md` | 商业化门槛 |
| `desktop-engine\docs\RAM_OPTIMIZATION.md` | RAM 策略说明 |
| `desktop-engine\docs\VALIDATION_REPORT.md` | 旧 v0.4 报告，必须更新 |

---

## 21. 明确停止点

本次任务停止在以下位置：

- 已完成现状只读核对和本交接文档。
- 没有继续运行 `cargo`、没有继续修复代码、没有启动 Studio/引擎、没有生成新包。
- 没有删除历史 `dist` 或 `target`。
- 没有把 0.7.0 标记为通过。
- 下一接手者应从“阶段 0：冻结和可追溯性”开始，而不是直接把现有源码打包给迁移设备。

这能保证后续工作不会误把旧 0.6.0 二进制、未验证的 0.7.0 源码和过期 v0.4 验证报告混为一个发布状态。
