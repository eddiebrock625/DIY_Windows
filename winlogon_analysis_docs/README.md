# Windows winlogon.exe 真实二进制逆向与微软内部源码树结构分析

## 1. 真实二进制取证说明 (Real Binary Forensics)

对 `C:\Windows\System32\winlogon.exe` 进行逆向取证分析，直接从目标二进制断言日志中提取出了微软官方 `winlogon` 内部源码路径：

### 微软官方内部 Source Tree (提取自 winlogon.exe 二进制):
* `clientcore\ds\security\umstartup\winlogon\core\logon.c` — 登录主状态机与凭据流转
* `clientcore\ds\security\umstartup\winlogon\core\globalstore.c` — 全局会话数据存储
* `clientcore\ds\security\umstartup\winlogon\core\userobj.c` — 用户 Token 与 Profile 对象
* `clientcore\ds\security\umstartup\winlogon\core\tracecollector.c` — 登录跟踪与 ETW 收集
* `onecore\ds\security\umstartup\candidateaccountmanagerpolicy\candidateaccountmanagerpolicy.cpp` — 账户策略管理
* `onecoreuap\internal\shell\inc\LogonTelemetryWinLogonHelpers.h` — 登录遥测辅助头文件

---

## 2. winlogon.exe 与 explorer.exe 真实二进制级别的关联机制

1. **注册表项硬编码**：`winlogon.exe` 中包含对 `Software\Microsoft\Windows NT\CurrentVersion\Winlogon` 的硬编码查询，调起 `Userinit` (userinit.exe) 和 `Shell` (explorer.exe)。
2. **桌面上下文**：二进制中显式绑定 `Winsta0\Winlogon` 和 `Winsta0\Default`，在 `CSession` 实例化后通过 `SwitchDesktop` 切换桌面。
3. **看门狗重启**：`winlogon.exe` 在拉起 `explorer.exe` 后，绑定进程 PID，通过 ETW `Wl_ShellReadyOrTimedOut` 监听就绪状态，并在崩溃时自动重启 Shell。
