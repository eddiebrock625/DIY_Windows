# v0.4.0 通用引擎重构

## 核心变化

- 配置升级到 schema v2，动作统一为 `provider + parameters`。
- 默认配置移除回收站和青柠业务，只保留中性通用区域。
- 新增受信任的外部动作插件注册表，插件无需修改引擎源码。
- 新增命名空间、路径隔离、直接参数数组、超时、参数枚举和 `maxPaths` 约束。
- 新增 `invoke` CLI，允许任意软件直接调用提供器。
- 新增 DIY Desktop Studio 本地设计前端。
- 集成原生 FolderColor 1.0.0 及四套预设，作为普通插件提供设置颜色和恢复动作。
- 动作事件以 `provider` 和 `parameters` 描述业务，不再依赖区域名称。

## 兼容性

v0.4.0 配置结构与 v0.3.0 不兼容。v0.3.0 的 `type: recycle/openUri/...` 必须迁移为 schema v2 provider。默认示例已提供新格式。

引擎权限仍为 `asInvoker`、`uiAccess=false`，升级不会修改 UAC/UIPI 行为。
