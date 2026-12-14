# 物理交互协议 v1

物理接口用于把用户自制动画、控制器或规则系统连接到桌面区域。第三方逻辑不注入引擎；它通过本机 JSONL 命令控制启用物理的区域，崩溃不会影响桌面输入线程。

## 启用

引擎配置：

```json
"physics": {
  "enabled": true,
  "commandPort": 47362,
  "tickHz": 60,
  "maxSpeed": 2400
}
```

区域配置：

```json
"physics": {
  "enabled": true,
  "gravityX": 0,
  "gravityY": 980,
  "damping": 0.995,
  "restitution": 0.65
}
```

`tickHz` 被限制在 15–240，命令队列最多 256 项、并发客户端最多 8 个、单命令最多 16 KiB 且具有总读取截止时间，速度受到 `maxSpeed` 硬限制。模拟线程每个 tick 最多处理 32 条命令，持续洪泛不会无限推迟物理更新。未启用时不创建物理线程或端口。

## 发现接口

引擎运行后写入：

```text
%LOCALAPPDATA%\DIYWindows\DesktopEngine\physics-runtime.json
```

文件包含 `protocolVersion`、回环地址、端口、会话令牌和进程 ID，大小上限为 4 KiB。引擎通过同目录临时文件原子替换运行描述，并在正常停止时删除它；读取端拒绝未知字段、半写内容和超限文件。创作者进程必须检查 PID、协议版本并为每条命令携带令牌。令牌生成失败时接口启动失败，不会退化为可预测令牌；令牌也不会发布到通用事件流。

## 请求

每个 TCP 连接发送一行 UTF-8 JSON，并读取一行响应：

```json
{"protocolVersion":1,"token":"...","command":"impulse","regionId":"general-zone","x":600,"y":-300}
```

命令：

- `impulse`：在现有速度上增加 X/Y 冲量。
- `setVelocity`：设置 X/Y 速度。
- `teleport`：把区域移动到虚拟桌面坐标 X/Y。
- `reset`：回到配置计算出的初始位置并清零速度。
- `snapshot`：读取全部物理区域的位置和速度；不需要 `regionId`。

成功和失败都返回结构化 JSON；已进入队列的有效请求会获得 `requestId`。命令具有 500 ms 的绝对执行截止时间：如果客户端在命令仍等待时取消或截止时间已到，模拟线程会返回 `COMMAND_EXPIRED` 或丢弃响应，且绝不会修改物理实体。已经在截止时间前取得执行权的命令会完成并返回结果。未知字段、错误版本、错误令牌、未知区域和超限命令会被拒绝。

## 创作边界

v1 接口负责时间步、位置、速度、重力、阻尼、屏幕边界碰撞和命令隔离。阻尼以 60 Hz 为参考按实际时间步换算；静止实体不提交窗口移动。模拟线程只计算位置并经有界通道投递更新，所有 `SetWindowPos` 都回到创建区域窗口的 Windows UI 主线程；通道压力只会合并渲染更新，不会阻塞模拟步进。Resource Governor 进入受限状态时实际 tick 自动减半，`physics.tick` 会报告当前频率。用户动画包负责视觉资源和事件到冲量/速度的创作逻辑。协议不允许第三方代码访问引擎内存、Explorer 或 Wallpaper Engine 的帧缓冲。
