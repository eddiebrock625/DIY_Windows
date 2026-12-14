# v0.7.0 验证报告

验证日期：2026-08-20
验证环境：Windows x64，主显示器 `1920×1080`、工作区 `1920×1040`、96 DPI。

## 自动验证结论

以下检查已通过：

- `cargo fmt --check`
- `cargo clippy --locked --all-targets -- -D warnings`
- `cargo test --locked`：83/83 通过，0 失败、0 忽略
- debug 构建：`cargo build --locked`
- 默认配置：`validate` 返回有效
- 系统诊断：`doctor` 返回 `configValid=true`、`gridLayoutValid=true`
- Studio 静态检查：JavaScript 可解析，DOM 引用无缺失或重复
- Studio 真实浏览器联调：页面加载后 URL 令牌被清除；布局、动作、显示器/DPI/网格与文件夹颜色页可访问；预览模块键盘移动从第 0 列更新到第 1 列；控制台无 JavaScript warning/error
- 桌面窗口 12 秒冒烟：正常启动并自动退出，退出码 0
- 实时事件流：从 `events.runtime.json` 发现端口/令牌，认证 ACK、两次 `engine.health` 和最终 `engine.stopped` 均成功；正常退出后运行描述删除
- x64 Release 便携目录：包内 `validate` 与 `doctor` 通过，`pluginCount=2`，FolderColor 的 apply/restore 均已注册；默认配置使用包摘要固定信任且无兼容 ID 警告
- Release 构建信息：静态 CRT、`asInvoker`、`uiAccess=false`、Windows 10 1809 最低基线、Windows 11 兼容标志均已写入

## 当前机器上的 Windows 网格结果

- Windows 图标单元：`75×75 px`
- 完整屏幕容量：`25×14` 格
- 工作区容量：`25×13` 格
- 默认 `2×2` 区域位于第 0 列、第 0 行
- 后端物理网格校验通过，无越界、重叠或自动重排

## 资源冒烟结果

12 秒 debug 冒烟采样：

- 启动工作集：约 12.15 MiB
- 实时健康采样工作集：约 12.28 MiB
- 实时健康采样私有提交：约 2.35 MiB
- 退出工作集：约 11.75 MiB
- 退出私有提交：约 2.05 MiB
- 事件终态：`eventsDropped=0`、`criticalPayloadsDegraded=0`、`slowClientsDisconnected=0`

该结果仅证明短时启动/退出和基础资源回收正常，不代表 24/72 小时稳定性认证。

30 秒 x64 Release 稳态采样（3 秒预热，103 个稳态样本）：

- 工作集：10.86 MiB → 10.98 MiB，峰值 10.98 MiB，增长 132 KiB
- 私有内存：2.34 MiB → 2.28 MiB，增长 -68 KiB
- 句柄：174 → 171，峰值 176，增长 -3
- 进程退出码：0；运行描述、监听和子进程均未残留

## 配置与插件提示

直接以 `config/default.json` 从源码目录运行时，配置文件本身有效，但会提示
`config/plugins` 不存在。原因是相对插件目录以配置文件所在目录解析；便携包会把
`config.json` 与 `plugins` 放在同一层，因此发布包布局不受此提示影响。

## 本轮新增自动覆盖

- `iconGrid` 必须使用整数列、行和跨度
- v2 小数网格的内存迁移与警告
- 固定网格与区域物理互斥
- Windows 列优先的最近空位分配
- 多格矩形完整占位
- 满网格错误
- 工作区原点与物理单元换算
- 不同 selector 指向同一物理显示器时共享占位
- Studio 新页面、显示器选择器、网格归一化和键盘移动关键路径
- 插件 SHA-256 信任固定与受限结构化输出
- 事件流令牌认证、错误令牌拒绝与运行描述生命周期
- 配置 1 MiB 限长读取与父进程/子进程联合预算
- 全局进程并发、聚合内存许可和 Shell worker UTF-16 协议
- previous、last-known-good、factory-safe 恢复快照

## 尚未完成的外部/人工认证

- Studio 的完整视觉像素级、无障碍与所有表单组合走查（关键交互和控制台检查已完成）
- 双屏、混合 DPI、纵向屏、负坐标副屏实机矩阵
- 顶部/左侧/自动隐藏任务栏实机矩阵
- Windows 设置中改变桌面图标间距后的热刷新实测
- Explorer 重启后的完整交互实测
- 屏幕阅读器、高对比度和完整键盘路径认证
- 24/72 小时压力与资源稳定性认证
- 代码签名、SmartScreen、安装升级/回滚
- ARM64 原生运行验证

这些项目不会改变已完成的代码语义，但在正式对外发布前仍应由测试人员完成。
