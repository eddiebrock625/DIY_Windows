# 动作插件协议 v1

每个插件位于独立目录，并包含 `manifest.json`。插件目录必须由 `pluginDirectories` 引用；只有插件信任项出现在 `trustedPluginIds` 时，其本地程序才能执行。兼容的裸 ID 仍可使用，但会产生加固提示；正式部署应使用 `engine.started`/doctor 中公布的 `trustKey`，格式为 `id@sha256:<64位摘要>`。摘要覆盖 manifest 原始字节和所有动作可执行文件内容，包被替换后原信任项不再匹配。

manifest 的 `apiVersion` 使用独立的插件协议版本常量，不与事件流协议版本联动；事件信封升级不会无故使已有插件失效。

## 动作清单

```json
{
  "id": "vendor.product",
  "name": "产品插件",
  "version": "1.0.0",
  "apiVersion": 1,
  "capabilities": [],
  "intents": ["vendor.product.apply"],
  "animations": [],
  "actions": [
    {
      "id": "vendor.product.apply",
      "displayName": "执行操作",
      "executable": "Action.exe",
      "arguments": ["apply", "${parameter.mode}", "${input.path}"],
      "runMode": "perPath",
      "timeoutMs": 10000,
      "maxPaths": 32,
      "parameters": [
        {
          "name": "mode",
          "displayName": "模式",
          "required": true,
          "default": "safe",
          "options": ["safe", "fast"]
        }
      ]
    }
  ]
}
```

## 运行模式

- `once`：整个动作只启动一次；`${input.path}` 表示第一个路径（若存在）。
- `perPath`：每个路径启动一次；没有输入路径时拒绝执行。

支持的完整参数模板：

- `${input.path}`
- `${input.pathCount}`
- `${region.id}`
- `${parameter.name}`

模板必须占据完整参数，不能嵌入字符串。引擎直接构造进程参数数组，不调用 `cmd.exe`、PowerShell 或其他 Shell。

## 验证和隔离

- 插件、动作和参数 ID 只允许有限 ASCII 标识字符。
- 动作 ID 必须是 `插件ID.*`，从根源避免跨插件覆盖。
- `executable` 必须是插件目录内的相对普通文件，规范化后仍须位于插件根目录。
- 引擎在发现插件时记录可执行文件的卷、文件 ID、大小和最后写入时间；每次启动前重新打开并复核，发现路径跳转或文件替换时拒绝启动。
- Windows 进程通过 `PROC_THREAD_ATTRIBUTE_JOB_LIST` 在 `CreateProcessW` 创建时直接进入受限 Job Object，不存在先运行再分配 Job 的窗口。系统不支持该属性或隔离配置失败时关闭失败，不降级为普通进程。
- Job Object 限制单棵进程树内存、活动进程数和 CPU 硬上限，并设置 `KILL_ON_JOB_CLOSE`；全局许可还限制并发进程树数量与聚合内存预留。成功、失败、取消和超时都会归还许可并清理剩余的子孙进程。
- `timeoutMs` 是整个已接受请求的绝对 deadline，排队、身份复核、参数展开、进程创建和等待都计入。
- `perPath` 的全部路径共享同一个 `timeoutMs` deadline，不会为每个路径重新计时。
- `maxPaths`、参数数目、参数长度和枚举值均有硬上限。
- 非零退出码映射为 `action.failed`。
- 插件崩溃不会让动作工作线程 panic；后续动作仍可继续。

动作进程的 stdin、stdout 和 stderr 默认连接到 `NUL`，不会把插件原始输出写入公共事件。需要结构化结果的 `once` 动作必须在 manifest 显式声明：

```json
{
  "outputFormat": "json-v1",
  "maxOutputBytes": 65536
}
```

`json-v1` 要求 stdout 是单个 UTF-8 JSON 对象；空输出、数组/标量、非 UTF-8、尾随非空数据和畸形 JSON 均以 `ACTION_OUTPUT_INVALID` 失败。stdout 与 stderr 共享 `maxOutputBytes`（1024..1048576）预算，溢出立即终止整个 Job。stderr 和原始字节永不进入事件；只有通过严格校验的 stdout 对象会出现在 `action.succeeded.output` 和 `invoke` 的 `output` 字段。为避免 `perPath` 聚合放大，v1 结构化输出仅允许 `once`，未声明时保持完全向后兼容的 `none` 行为。

引擎内部需要捕获输出的受控辅助进程使用 stdout/stderr 联合字节预算，而不是每个流各自获得完整预算。超过预算、取消或 deadline 到期时会终止整个 Job，并在最长 2 秒的回收窗口内等待根进程退出。向隔离 worker 发送的大型 stdin 由独立 writer 完成，因此 worker 拒绝读取时不会阻塞动作线程响应取消或超时。

Windows Shell 内置动作也不在动作工作线程直接调用 `ShellExecuteExW`：引擎通过同一个已签名/校验的主程序启动隐藏 `internal-shell-worker`，使用有长度上限的 UTF-16 二进制 stdin 协议，并复用全局并发、聚合内存、CPU、deadline 与 Job 清理策略。这是故障隔离，不改变 Shell 自身的权限和业务语义。

## 稳定失败码

`action.failed` 的 `code` 至少可能包含：

- `ACTION_CANCELLED`：引擎停止或监督器收到取消。
- `ACTION_TIMEOUT`：请求的绝对 deadline 到期。
- `ACTION_PROVIDER_IDENTITY_CHANGED`：发现后可执行文件身份发生变化。
- `ACTION_PROCESS_SPAWN_FAILED`：无法创建子进程或标准句柄。
- `ACTION_PROCESS_ISOLATION_FAILED`：无法配置原子 Job/继承句柄限制。
- `ACTION_PROCESS_EXIT_FAILED`：进程以非零退出码结束。
- `ACTION_PROCESS_WAIT_FAILED`、`ACTION_PROCESS_REAP_TIMEOUT`：等待或有界回收失败。
- `ACTION_OUTPUT_LIMIT_EXCEEDED`、`ACTION_OUTPUT_READ_FAILED`：受控辅助进程输出超限或管道读取失败。
- `ACTION_OUTPUT_INVALID`：显式 `json-v1` 输出不符合单 UTF-8 JSON 对象合同。
- `ACTION_STDIN_FAILED`：隔离 worker 的输入管道写入失败。
- `ACTION_EXECUTION_FAILED`：不属于上述分类的动作校验或系统调用失败。

该协议提供进程级故障隔离，但不是恶意代码沙箱。受信任插件拥有当前用户本来具备的权限。

## 通用调用

```text
diy-desktop-engine.exe invoke --config config.json --provider vendor.product.apply --path D:\Target --parameters {"mode":"safe"}
```

成功输出 JSON 并返回 0；校验、超时、退出码或权限失败返回非 0。
