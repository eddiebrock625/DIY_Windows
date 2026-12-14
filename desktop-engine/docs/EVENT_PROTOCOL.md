# Desktop Engine Event Protocol v1

事件端口仅绑定到 `127.0.0.1`，传输 UTF-8 JSON Lines。每行是一个完整 JSON 对象。回环地址不是 Windows 用户安全边界，因此实时流必须先完成随机令牌认证。

引擎启动时在日志目录原子写入 `events.runtime.json`，其中包含 `protocolVersion`、`host`、实际 `eventPort`、随机 `token`、`processId` 和 `instanceId`。文件不超过 4 KiB；崩溃重启时可原子覆盖旧描述，正常停止时删除。客户端必须读取该文件并核对协议版本和进程 ID，不能假定默认端口始终可用。

连接后 2 秒内，客户端必须发送唯一一行认证帧：

```json
{"protocolVersion":1,"token":"运行描述中的随机令牌"}
```

服务端成功时先返回 `{"ok":true,"protocolVersion":1,"stream":"events"}`，随后只发送新事件；令牌错误、帧超过 512 字节、不是单个 JSON 对象或超时都会断开。历史事件仍从 `%LOCALAPPDATA%\DIYWindows\DesktopEngine\logs\events.jsonl` 读取。仓库的 `scripts/watch-events.ps1` 已实现描述符发现、认证和 ACK 校验。

## 信封

```json
{
  "protocolVersion": 1,
  "instanceId": "18420-1787000000000-1",
  "sequence": 8,
  "timestampUnixMs": 1787000000000,
  "event": "drag.enter",
  "regionId": "general-zone",
  "payload": {
    "accepted": true,
    "animationId": "demo.preview"
  }
}
```

## 事件

```text
engine.started
engine.stopped
engine.error
engine.warning
engine.health
engine.resource-constrained
engine.resource-recovered
region.ready
display.changed
dpi.changed
pointer.click
drag.enter
drag.over
drag.leave
drag.drop
action.queued
action.started
action.succeeded
action.failed
action.cancelled
```

每个信封都包含 `instanceId`。`engine.started` 的 payload 还包含同一实例 ID、引擎版本、经过脱敏的区域摘要、显示器、插件和不可变权限策略。URI、文件路径和 Shell 目标不会进入区域摘要。为避免泄露用户数据，`drag.drop` 只提供项目数量，不提供路径。

`action.queued`、`action.started`、`action.succeeded`、`action.failed` 使用同一个 `requestId` 关联。`sequence` 由唯一的事件线程在实际提交到日志/实时流之前分配，因此同一 `instanceId` 内严格递增；并发生产者的调用先后不构成协议顺序。普通事件若在进入事件线程之前因队列已满或超限被拒绝，不会预占序列号。持久日志不包含瞬态事件，因此日志中的序列空洞是正常现象；实时客户端看到空洞则表示连接期间漏收或重新连接，不能据此猜测动作结果。

动作生命周期的 payload 使用稳定字段 `provider`、`parameters` 和 `itemCount`。`engine.emit` 会保留参数值，作为通用事件上下文；其他内置或外部执行器默认只记录参数名并标记 `redacted=true`，避免令牌、URI 或本地路径进入持久日志。外部动画或软件根据 provider 决定表现，不应根据区域名称猜测回收站、网页或其他业务。

事件队列和客户端数量都有上限。普通事件使用有界队列，压力下允许丢弃并计入 `eventsDropped`。`action.succeeded`、`action.failed`、`action.cancelled` 和 `engine.stopped` 使用独立的保留优先队列；队列压力不会静默丢弃这些终态，必要时生产者会短暂等待。若终态 payload 超过 `maxEventBytes`，仍会发送同事件名的降级信封，payload 包含 `deliveryDegraded=true`，并计入 `criticalPayloadsDegraded`。

达到 `maxEventClients` 后，服务端拒绝新连接，不会驱逐已经连接的客户端。每个客户端最多保留当前一条完整的换行结尾帧；上一帧尚未发送完成时不会开始下一帧，持续不读取的客户端会被断开，不能阻塞桌面输入和文件动作。TCP 在断开时仍可能留下最后一个无换行的字节片段，客户端必须丢弃该尾部片段，不能把它与重连后的数据拼接。

引擎关闭使用排空握手：先停止接受新事件，再处理已接收的优先/普通事件，随后同步 JSONL 文件并返回 ACK。`engine.stopped` 在握手之前提交，因此成功 ACK 表示其完整信封已经交给持久日志；日志写入或同步失败会返回错误而不是静默成功。实时慢客户端不参与持久化 ACK。

`drag.over` 是瞬态事件：仍通过 TCP 实时发送，但不写入 JSONL 日志。它受 `dragOverIntervalMs` 节流，动画不得依赖收到每一个鼠标移动点。

失败事件包含 `permissionPolicy: no-elevation`。动画宿主不得把它解释为需要调整 UAC 或 UIPI；只应播放失败/弹回动画并显示普通错误状态。

## 兼容规则

- 客户端必须检查 `protocolVersion`。
- 客户端必须通过运行描述发现端口并完成令牌认证，不能把回环 TCP 当成可信边界。
- 未识别的事件和字段必须忽略。
- 客户端必须按 `instanceId` 区分引擎重启，不能假定 `sequence` 跨实例连续。
- 客户端只能解析以换行结束的完整 JSON；连接结束时的无换行尾部必须丢弃。
- 破坏性协议变更会增加 `protocolVersion`。
