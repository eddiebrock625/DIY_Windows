# Windows 10/11 兼容基线

## 产品基线

- 最低技术版本：Windows 10 1809，build 17763。
- 支持 Windows 11；Windows 10 与 Windows 11 使用 Microsoft 规定的同一个 `supportedOS` manifest GUID。
- 当前交付 x64 与 x86：x86 面向 Windows 10 老设备；Windows 11 on Arm 可按 Microsoft 支持能力模拟运行 x86/x64 包。原生 ARM64 构建仍需 ARM64 MSVC 工具链和真机认证。
- 程序启动前使用版本条件 API 检查 `10.0.17763`，不满足时不会创建区域或执行文件动作。
- MSVC CRT 静态链接，目标设备不要求另装 Visual C++ Redistributable、.NET、PowerShell 7 或 AutoHotkey。

## 生命周期和商业支持

“可以运行”与“仍被操作系统厂商安全支持”是两件事。普通 Windows 10 22H2 已在 2025-10-14 结束常规支持；本产品仍保持技术兼容，但商业部署应使用 Windows 10 ESU、仍在生命周期内的 LTSC，或迁移到受支持的 Windows 11 版本。

Windows 11 商业支持跟随 Microsoft 当前服务版本。发布测试矩阵必须按 Home/Pro 与 Enterprise/Education 各自周期滚动更新，不能把一次构建永久标记为“支持所有未来 Windows 11”。

官方依据：

- [Application manifests](https://learn.microsoft.com/en-us/windows/win32/sbscs/application-manifests)
- [Windows 10 release information](https://learn.microsoft.com/en-us/windows/release-health/release-information)
- [Windows 11 Home and Pro lifecycle](https://learn.microsoft.com/en-us/lifecycle/products/windows-11-home-and-pro)
- [GetSystemMetricsForDpi requirements](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getsystemmetricsfordpi)
- [How emulation works on Arm](https://learn.microsoft.com/en-ca/windows/arm/apps-on-arm-x86-emulation)

## 兼容测试要求

- Windows 10 22H2 x86/x64、Windows 10 LTSC 2019/2021。
- Windows 11 当前仍受支持的 x64 与 ARM64 版本。
- 标准用户、本地账户、Microsoft 账户、域账户。
- 100%、125%、150%、175%、200% 缩放；单屏、多屏、负坐标、横竖屏、热插拔。
- Explorer 重启、睡眠恢复、显示驱动重置、Wallpaper Engine 静态/动态场景。
- 本地盘、可移动盘、网络盘、OneDrive 占位符和受保护路径的回收失败降级。

未在真实目标系统完成的组合必须标记为“设计兼容/待认证”，不能写成“已认证”。
