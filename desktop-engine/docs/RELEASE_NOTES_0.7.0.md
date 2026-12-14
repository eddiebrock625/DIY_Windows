# DIY Desktop Engine 0.7.0

## Studio 视觉与交互

- Studio 页面拆分为编译内嵌的 `src/studio.html`，不增加部署文件依赖。
- 采用更清晰的 Windows 11 风格顶栏、区域列表、属性卡片和桌面预览。
- 增加目标显示器选择、DPI/工作区/网格摘要、未保存状态、忙碌状态和响应式布局。
- 图标网格区域支持拖动吸附、方向键逐格移动、首个空位创建、碰撞提示和单位换算。
- 文件夹颜色页统一视觉层级并保留原有预设、排序、应用与恢复能力。

## Windows 固定图标网格

- Studio 状态接口返回每台显示器的屏幕/工作区尺寸、DPI、Windows 图标单元与可用列行数。
- `iconGrid` 采用整数列、行、列跨度和行跨度；默认配置与示例已迁移为整数。
- 新配置严格拒绝小数网格；v2 历史文件加载时在内存中吸附并提供迁移警告。
- 原生批量分配器按配置顺序维护占位，冲突时寻找最近空位，同距离采用 Windows 列优先顺序。
- Studio 保存和 `validate` 对当前物理显示器执行严格越界/重叠检查；运行旧配置时安全重排并发布警告。
- 图标间距加入布局签名；显示器、任务栏、DPI 或系统图标间距变化后重新解析区域。
- 固定网格与连续像素区域物理互斥。

## 兼容与边界

- 最低系统仍为 Windows 10 1809（build 17763）。
- 网格单元来自 Windows 系统图标间距指标；引擎不读取、移动或自动避让 Explorer 中已有快捷方式的位置。
- `pixels` 和 `percent` 保持原有连续坐标能力。

## 后端可靠性与安全

- Action dispatcher 在成功接收时发布 `action.queued`，关停状态由所有 clone 共享；并发 submit/shutdown 保证已接受请求恰一终态且预算归零。
- 外部进程通过 `STARTUPINFOEX + PROC_THREAD_ATTRIBUTE_JOB_LIST` 创建时原子进入 Job；请求从接收时刻使用单一总 deadline，覆盖排队、stdin、执行和 `perPath` 全路径。
- stdout/stderr 使用联合预算，取消、超时和超限都会终止完整进程树并有界回收。
- 插件 manifest 使用同句柄限长 UTF-8 读取、确定性发现和重复 ID 全隔离；执行前复核文件 ID，可选 `id@sha256:` 固定包信任。
- 插件可显式 opt-in `json-v1` 结构化输出；只接受单个 UTF-8 JSON 对象，原始输出与 stderr 不进入事件。
- EventHub 由单 worker 分配 sequence，每个信封包含 instanceId；动作终态和 `engine.stopped` 使用保留通道，并提供持久化 flush ACK。
- 实时事件流通过原子运行描述和每实例 GUID 令牌认证；未认证或慢速握手连接不会获得事件。
- 插件与内部 worker 共享并发/聚合内存预算，Job 增加 CPU 硬帽；打开路径、URI 和 Shell 目标也已迁移到可取消隔离 worker。
- Studio 严格执行 HTTP/1.1 framing、Host/Origin/令牌校验与安全响应头，拒绝请求走私形态并从浏览器 history 清除 token。
- Studio 维护 previous、last-known-good 和 factory-safe 三层恢复链；所有配置读取都有 1 MiB 硬上限。
- Physics pending 超时不会幽灵执行，每 tick 最多处理 32 条命令；窗口位置更新回到 Windows UI 主线程。
- Resource Governor 使用真实持续毫秒阈值、采样心跳和 panic 诊断，不再让采样间隔改变治理语义。
- 崩溃标记固定三代轮转且不写 panic payload/路径；新增允许列表诊断导出与删除命令。

## 最终验证

- `cargo fmt --check`、`cargo check --locked`、`cargo clippy --all-targets --locked -- -D warnings` 全部通过。
- 83/83 Rust 测试通过。
- 12 秒认证事件流 smoke 与 30 秒 Release 资源采样通过，退出后无进程、运行描述或监听端口残留；30 秒内私有内存与句柄均未增长。
