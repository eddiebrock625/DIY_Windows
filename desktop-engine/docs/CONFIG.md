# 配置与布局协议 v2

`schemaVersion` 当前固定为 `2`。配置采用严格字段模式，未知字段直接失败。

## 顶层字段

- `eventPort`：只绑定 `127.0.0.1` 的 JSONL 事件端口。
- `showTestLabels`：是否在区域中显示测试名称。
- `pluginDirectories`：插件目录，安全相对路径以配置文件目录为基准。
- `trustedPluginIds`：允许执行本地程序的信任项。兼容模式可写插件 ID；正式部署推荐使用发现事件/doctor 报告的 `id@sha256:<64位摘要>`，把信任绑定到 manifest 与动作可执行文件内容。
- `logDirectory`：可选日志目录。
- `reliability`：有界队列、日志、拖放和事件频率参数。
- `physics`：物理命令端口、时间步和速度硬上限。
- `resourceGovernance`：持续资源采样、软/硬阈值、插件 Job 和桌面表面预算。
- `regions`：最多 128 个桌面交互区域。

每个区域可通过自己的 `physics` 字段启用物理实体并设置重力、阻尼和反弹系数。完整合同见 [物理交互协议](PHYSICS_PROTOCOL.md)。

Studio 保存时在配置同目录维护 `<配置文件名>.previous`、`<配置文件名>.last-good` 和 `<配置文件名>.factory-safe`。运行中的引擎采用进程级事务热切换；新实例无法启动时先恢复最近可用配置，失败时再依次尝试 last-known-good 和内置的中性 factory-safe。全部恢复失败时保持引擎停止，Windows 原生桌面不受影响。所有配置和恢复快照在解析前都受 1 MiB 读取硬上限保护。

## 区域动作

所有动作统一使用同一结构：

```json
{
  "provider": "vendor.product.action",
  "parameters": { "name": "value" }
}
```

引擎核心不需要知道第三方动作的业务含义。配置校验负责通用大小和标识限制，插件运行时负责该提供器的参数契约。

内置提供器：

- `engine.emit`：只产生动作生命周期事件，`parameters` 可作为事件上下文。
- `windows.recycle`：参数必须为空，区域输入必须允许拖放。
- `windows.openUri`：参数 `uri`。
- `windows.openShell`：参数 `target`，必须以 `shell:` 开始。
- `windows.openPath`：参数 `path`。

文件夹颜色示例：

```json
{
  "provider": "diywindows.folder-color.apply",
  "parameters": { "color": "blue" }
}
```

## 布局

显示器选择器：

- `{ "type": "primary" }`
- `{ "type": "index", "index": 1 }`
- `{ "type": "device", "name": "\\\\.\\DISPLAY1" }`

坐标单位：

- `pixels`：96-DPI DIP，按目标显示器 DPI 缩放。
- `percent`：目标显示器工作区百分比，适合跨设备。
- `iconGrid`：固定 Windows 桌面图标网格。`x/y` 是从 0 开始的整数列和行，`width/height` 是至少为 1 的整数列跨度和行跨度。

`iconGrid` 的单元宽高来自目标显示器 DPI 下的 `SM_CXICONSPACING / SM_CYICONSPACING`。网格原点是所选完整屏幕或工作区的左上角；`useWorkArea=true` 时会避开任务栏。可用列数和行数按 `floor(区域像素尺寸 / 单元像素尺寸)` 计算，右侧或底部不足一个完整单元的余量不参与放置。

同一物理显示器和同一种工作区模式下，启用的固定网格区域不能重叠。引擎按配置顺序分配区域：请求槽位可用时保持原位；越界或被占用时按曼哈顿距离寻找最近空位；距离相同则按 Windows 常见的列优先顺序选择，即同一列从上到下，再进入右侧下一列。Studio 保存和 `validate` 命令要求请求位置本身有效，不接受需要自动重排的配置；直接运行旧配置时，引擎仍会安全重排并发布 `LAYOUT_REFLOWED` 警告。

v2 历史配置可能包含小数 `iconGrid`。从文件加载时，引擎会在内存中四舍五入为整数槽位并产生迁移警告；Studio 保存后才永久写回。直接提交的新配置必须已经是整数。固定 `iconGrid` 与区域 `physics.enabled=true` 互斥，因为连续像素物理运动会破坏槽位不变量。

示例：

```json
{
  "unit": "iconGrid",
  "x": 2,
  "y": 0,
  "width": 2,
  "height": 1,
  "useWorkArea": true
}
```

这表示从左侧第 3 列、顶部第 1 行开始，占 2 列 × 1 行。系统网格只定义本产品区域的位置，不代表引擎读取、移动或避让 Explorer 已有的桌面图标。

输入模式：

- `passThrough`：点击与拖放穿透。
- `dropOnly`：只接收 OLE 文件拖放。
- `clickOnly`：只接收点击。
- `interactive`：点击与拖放。

## 动画绑定

`animationBindings` 把 `drag.enter`、`drag.leave`、`pointer.click`、`action.started`、`action.succeeded`、`action.failed` 等事件映射到插件声明的 `animationId`。引擎发布事件，但不限制宿主使用 WebView、DirectComposition、DirectX 或第三方壁纸接口。

透明覆盖动画可兼容多数静态和动态壁纸。真正读取或扭曲第三方壁纸像素仍需要对方提供纹理或捕获接口，不能由通用引擎无条件保证。

## 可靠性

默认 RAM 相关参数：

```json
{
  "eventQueueCapacity": 512,
  "maxEventBytes": 65536,
  "actionQueueCapacity": 64,
  "maxDropItems": 512,
  "maxDropPathBytes": 4194304,
  "actionQueueMemoryBytes": 33554432,
  "maxEventClients": 8,
  "dragOverIntervalMs": 50
}
```

`eventQueueCapacity × maxEventBytes` 不能超过 32 MiB。动作队列还使用全局请求许可和字节租约：发送失败、完成、panic 或取消时都会自动归还。外部提供器还具有自己的 `maxPaths`、`timeoutMs` 和参数上限。

默认资源治理策略每 5 秒采样私有提交、工作集、进程句柄、GDI、USER 和 Windows 系统低内存状态。`softLimitDurationMs`、`hardLimitDurationMs`、`recoveryDurationMs` 分别控制持续软超限、持续硬超限和稳定恢复的真实时长，默认 15 秒、15 秒和 30 秒；调整采样间隔不会再改变治理语义。Windows 系统低内存通知仍会立即进入受限模式。每个成功样本的 `engine.health` 都携带采样健康状态与 Unix 毫秒时间戳；治理线程 panic 会发布 `RESOURCE_GOVERNOR_PANICKED`。持续软超限时暂停接收新动作并把物理频率减半；恢复阈值以下连续稳定后自动恢复。持续硬超限会请求主线程安全退出，销毁桌面窗口并回到 Windows 原生桌面。旧字段 `hardLimitSamples` 仅为 v2 配置兼容保留，不再决定退出时长。该机制不调用 `EmptyWorkingSet`，避免用硬缺页换取表面上的工作集下降。

插件 Job 默认限制单棵进程树为 256 MiB、最多 8 个进程、CPU 硬上限 50%。跨动作另有最多 4 个并发受控进程树和 512 MiB 聚合内存预留预算；因此默认最多同时运行两棵按 256 MiB 预留的进程树。等待全局许可的时间计入请求 deadline。`windows.recycle`、`windows.openPath`、`windows.openUri` 与 `windows.openShell` 也通过受控同 EXE worker 执行，Shell 动作默认 15 秒超时，不会把不可取消的 Shell 调用留在区域动作线程。所有启用桌面区域的 DWM 表面合计默认不超过 64 MP；启用物理区域数乘 `tickHz` 默认不超过 7680。

资源治理的关键进程字段为 `maxConcurrentPluginProcesses`、`pluginAggregateMemoryMib`、`pluginCpuRatePercent` 和 `shellActionTimeoutMs`。父进程的动作与事件内存预算之和不能超过父进程硬私有内存阈值的 75%，避免合法配置先把自身预算耗尽。

## 权限不变量

引擎固定为 `asInvoker`、`uiAccess=false`，不会因提供器请求自动提权。插件继承当前用户权限；Windows 拒绝的操作会返回失败。
