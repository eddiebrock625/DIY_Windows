# 1.0 支持与质量矩阵

| 项目 | 级别 | 当前证据 |
|---|---|---|
| Windows 10 22H2 x64 | 支持 | build 19045 实机编译、doctor、安装预检、核心回归 |
| Windows 11 x64 | 支持 | Windows 10+ manifest、x64 原生构建、经典菜单兼容合同 |
| Windows 11 ARM64 | 兼容支持 | 使用微软内置 x64 仿真运行；原生 ARM64 构建需补装 VS ARM64 C++ 工具链后验收 |
| NTFS | 支持 | apply/restore、属性、备份、Shell 图标回归 |
| Windows PowerShell 5.1 | 支持 | 安装/卸载关键脚本 UTF-8 BOM 与 PS5 语法/预检 |
| PowerShell 7 | 支持 | 全量开发与回归入口 |
| Explorer 颜色列/排序/分组 | 支持 | 110 个 FolderTypes 模板合同测试 |
| 颜色预设/自定义导入 | 支持 | 4 套内置方案、7 色 SHA-256 导入校验、稳定图标别名回归 |
| 自定义排序/GUI 配置合同 | 支持 | JSON schema v1、拖拽等价顺序、隐藏 UInt32 SortRank、开关回归 |
| SMB、ReFS、FAT/exFAT、云占位 | 尽力兼容 | 发布前需对应环境验收 |
| 32 位 Windows | 不支持 | 1.0 仅提供 64 位构建 |

## 内存门禁

测试场景：2,000 个直接子目录迁移、3 MiB 原始 `desktop.ini` 着色/恢复、4 MiB 超限拒绝。

当前 Windows 10 x64 实测峰值工作集：

- 流式迁移：6.57 MiB
- 3 MiB 配置着色：22.80 MiB
- 3 MiB 配置恢复：19.88 MiB
- 超限拒绝：11.75 MiB

发布门禁为所有上述场景不超过 64 MiB。迁移不保存子目录列表，额外内存不随子目录数量线性增长。

## 发布前仍需外部完成

- 使用受信任的组织代码签名证书签署 EXE 和最终安装包。
- 在 Windows 11 x64 与 ARM64 实机或干净虚拟机执行安装、着色、恢复、修复和卸载验收。
- 对将要承诺支持的 SMB/OneDrive/ReFS 环境执行专项测试。
