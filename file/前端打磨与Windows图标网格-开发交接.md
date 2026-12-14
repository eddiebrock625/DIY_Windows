# DIY Desktop Engine 0.7.0 开发完成与后续交接

> 更新日期：2026-08-20  
> 工作区：`D:\DIY_windows`  
> 项目：`D:\DIY_windows\desktop-engine`  
> 当前结论：**前端重构与 Windows 固定图标网格的代码开发已完成；自动测试、debug 构建、配置诊断和桌面冒烟已通过。正式发布前仍需人工视觉、多显示器实机矩阵和签名认证。**

## 1. 目标与最终语义

本轮解决两个核心问题：

1. Studio 从旧的简易三栏表单升级为可持续维护的 Windows 11 风格配置界面。
2. `iconGrid` 不再是可以用小数任意移动的连续坐标，而是由 Windows 显示器、DPI、任务栏工作区和系统图标间距共同决定的固定槽位。

最终协议保持 schema v2，但语义已经收紧：

- `x`：从 0 开始的整数列。
- `y`：从 0 开始的整数行。
- `width`：整数列跨度，最小为 1。
- `height`：整数行跨度，最小为 1。
- `useWorkArea=true` 时以任务栏工作区左上角为原点。
- 网格单元来自目标显示器 DPI 下的 `SM_CXICONSPACING / SM_CYICONSPACING`。
- 列行容量使用向下取整，因此右侧和底部允许保留不足一个单元的边缘余量。
- `pixels` 和 `percent` 仍保留连续坐标能力。

## 2. 已完成：Studio 前端

### 2.1 工程结构

- 新页面位于 `desktop-engine/src/studio.html`。
- `studio.rs` 通过 `include_str!("studio.html")` 把页面编译进单一可执行文件。
- 旧 `_LEGACY_STUDIO_HTML` 已删除，不再存在两套页面误改风险。
- 不增加运行时前端文件或 Web 框架依赖。

### 2.2 视觉与信息架构

- Windows 11 风格顶栏、状态灯、分段导航、主次按钮层级。
- 区域列表展示启用状态、输入方式、布局单位、显示器和当前位置。
- 属性区按基本信息、交互与动作、显示器与布局、外观和高级 JSON 分组。
- 保存、启动、停止、回滚、安全模式和关闭操作具有忙碌状态与重复点击保护。
- 提供未保存标记、离页提醒、成功/警告/错误状态反馈。
- 文件夹颜色页保留预设、排序、应用和恢复能力，并统一视觉语言。
- 窄屏改为上下布局，不再直接隐藏关键预览。
- 已加入 `:focus-visible`、`aria-live`、减少动画和高对比模式基础支持。

### 2.3 真实 Windows 网格预览

`/api/state` 返回每台显示器：

- 设备名、序号、主屏标记；
- DPI；
- 完整屏幕和工作区尺寸；
- Windows 图标单元宽高；
- 两种表面的可用列数与行数。

Studio 会根据区域的 `primary / index / device` selector 找到真实物理显示器，并根据
`useWorkArea` 选择相应表面。预览画布使用真实宽高比和真实单元比例，不再硬编码
`20 × 12.5` 或固定 16:9。

### 2.4 固定槽位交互

- 新建区域默认采用 `iconGrid`。
- X/Y 输入步长为 1，跨度输入最小为 1。
- 拖动时按可视单元计算位移并 `Math.round` 到整数槽位。
- 方向键每次移动一个槽位。
- 多格区域占用完整矩形，不只占左上角。
- 冲突时查找最近空位；同距离按 `column * rows + row` 排序，即 Windows 常见的先从上到下、再进入下一列。
- 网格已满时不覆盖其他区域，而是恢复并显示提示。
- 单位切换会换算相对位置，避免把 `50%` 误解释成第 50 列。
- 保存和启动前都会进行碰撞检查。
- 前端刷新状态时会重新读取显示器网格，避免系统设置变化后继续使用旧尺寸。

## 3. 已完成：配置协议与迁移

- `EngineConfig::validate()` 严格拒绝非整数 `iconGrid`。
- 严格拒绝 `iconGrid` 区域同时启用连续像素物理模拟。
- 新增 `load_with_warnings()`：旧 v2 小数配置加载时在内存中吸附为整数，并返回逐区域迁移警告。
- 不会在用户未保存时静默重写旧配置文件。
- Studio 保存和 CLI `validate` 都会执行当前机器的物理网格越界/重叠校验。
- 默认配置和三个示例已迁移为整数网格：
  - 默认区域：`0,0,2,2`
  - 网页入口：`2,0,2,1`
  - 回收区域：`0,0,2,2`
  - 文件夹颜色：`4,0,2,2`

## 4. 已完成：Windows 原生权威布局

### 4.1 批量布局与占位

原生端不再让每个区域各自独立计算。现在统一通过批量布局：

- 将 selector 解析为物理显示器；
- 以“物理显示器 + 是否工作区”建立占位表面；
- 按配置顺序稳定分配；
- 优先保留请求槽位；
- 冲突或显示容量缩小时查找最近空位；
- 满网格或跨度大于表面时返回明确错误；
- 计算最终物理像素矩形。

引擎启动、窗口创建、布局刷新、桌面表面预算和 Studio 后端校验共享同一套结果，避免预览、保存和运行时各说各话。

### 4.2 系统变化处理

- 图标单元宽高已加入布局签名。
- `WM_DISPLAYCHANGE`、`WM_SETTINGCHANGE`、`WM_DPICHANGED` 和 `TaskbarCreated` 会重新走权威布局。
- DPI 变化不再盲目沿用 Windows 建议矩形。
- 运行旧配置或系统容量缩小时，如果位置必须变化，会产生 `LAYOUT_REFLOWED / layout.reflowed` 提示。
- 运行时保留配置顺序，不依赖 `HashMap` 的非稳定顺序。

### 4.3 明确边界

当前实现对应“Windows 系统图标网格”，不是 Explorer 图标数据库：

- 不读取每个桌面快捷方式的实际坐标。
- 不移动 Explorer 图标。
- 不承诺自动避让桌面上已有快捷方式。
- 没有使用跨进程 `SysListView32/LVM_GETITEMSPACING`；这避免 Explorer 卡顿时同步消息拖住引擎。

如未来产品必须像素级复刻 Explorer 当前桌面间距，可以增加带超时的
`LVM_GETITEMSPACING` 查询，并继续以系统指标作为降级，但这不是本轮缺陷。

## 5. 已完成：测试、构建与运行验证

已通过：

- `cargo fmt --check`
- `cargo clippy --locked --all-targets -- -D warnings`
- `cargo test --locked`：78/78，0 失败、0 忽略
- `cargo build --locked`
- 0.7.0 debug `validate --config .\config\default.json`
- 0.7.0 debug `doctor`：`configValid=true`、`gridLayoutValid=true`
- Studio JavaScript 语法检查
- Studio DOM 引用检查：68 个 ID、55 个引用，无缺失、无重复
- 5 秒桌面窗口冒烟，退出码 0

当前实机得到：

- 显示器：1920×1080，工作区 1920×1040，96 DPI。
- Windows 单元：75×75 px。
- 完整屏幕：25×14 格；工作区：25×13 格。
- 冒烟启动工作集约 11.92 MiB，退出约 11.54 MiB。

本轮还同步更新了 `Cargo.lock`，纳入插件包 SHA-256 固定所需的 `sha2` 依赖；锁定模式下的 Clippy 和测试已重新通过。

## 6. 仍需人工或发布环境完成

下面不是尚未实现的代码功能，而是当前代理环境不能代替的外部验收：

1. 启动 Studio 后用实际浏览器完整走查页面，并检查 DevTools 无运行时异常。
2. 手工验证新增/拖动/方向键/单位切换/保存/热应用/回滚/安全模式。
3. 在双屏、不同 DPI、纵向屏、负坐标副屏上验证预览与原生窗口一致。
4. 测试顶部、左侧和自动隐藏任务栏。
5. 在 Windows 设置中切换桌面图标大小/间距，确认热刷新。
6. 重启 Explorer 后验证重新锚定。
7. 完成屏幕阅读器、高对比和完整键盘路径认证。
8. 运行 24/72 小时压力与资源稳定性测试。
9. 完成代码签名、SmartScreen、安装升级/回滚和 ARM64 真机认证。

## 7. 发布与打包状态

- debug 构建和运行验证已完成。
- release 构建已启动，按工作区约定由用户直接监控；本文件不在没有终端结果的情况下提前宣称成功。
- 尚未生成新的便携 ZIP；不得把历史 `dist` 中的 0.6.0 包当成 0.7.0。
- release 成功后应运行：

```powershell
cd D:\DIY_windows\desktop-engine
.\scripts\build-portable.ps1 -Architecture x64
```

脚本会生成带时间戳的目录和 ZIP、写入 BUILD-INFO、生成 SHA-256 清单，并对包内配置执行校验。

## 8. 已知非阻塞提示

从源码目录直接执行：

```powershell
.\target\debug\diy-desktop-engine.exe validate --config .\config\default.json
```

会提示 `config/plugins` 不存在。配置依然有效；这是因为插件相对路径按配置文件所在目录解析。发布脚本会将 `config.json` 与 `plugins` 放在同一层，因此便携包不受影响。若希望源码开发体验也无提示，可另建开发配置或调整目录组织，不建议放宽相对路径逃逸约束。

## 9. 关键文件索引

- `desktop-engine/src/studio.html`：新版 Studio HTML/CSS/JS。
- `desktop-engine/src/studio.rs`：本地 HTTP/API、状态、保存和后端网格校验。
- `desktop-engine/src/config.rs`：严格网格语义与旧配置迁移。
- `desktop-engine/src/platform/windows.rs`：Windows 网格快照、批量占位、系统消息刷新。
- `desktop-engine/src/platform/mod.rs`：平台能力导出。
- `desktop-engine/config/default.json`：整数网格默认配置。
- `desktop-engine/examples/*.json`：整数网格示例。
- `desktop-engine/docs/CONFIG.md`：配置协议。
- `desktop-engine/docs/STUDIO.md`：Studio 操作说明。
- `desktop-engine/docs/TEST_MATRIX.md`：回归矩阵。
- `desktop-engine/docs/VALIDATION_REPORT.md`：实际验证结果。
- `desktop-engine/docs/RELEASE_NOTES_0.7.0.md`：版本说明。

## 10. 后续接手的最短步骤

1. 先确认 release 编译终端最终退出码。
2. 启动 Studio，由测试人员执行第 6 节的人工走查。
3. 跑多显示器/DPI/任务栏矩阵并记录结果。
4. 执行 x64 便携打包脚本，核验 ZIP 和 SHA-256。
5. 完成签名与正式发布流程。

不要重新实现前端吸附或另一套网格分配器；后续修改必须继续复用当前的前后端网格语义和原生批量布局。
