# EasyTier GUI Rust

以 EasyTier 官方 GUI 为参考、使用 Rust 和 egui / eframe 开发的原生桌面客户端。界面与网络管理逻辑使用 Rust，网络能力复用 EasyTier 官方内核，无需 Node.js 或 WebView2 即可运行。

这是一个非官方的社区项目，目前主要面向 **Windows x64**，仍处于开发测试阶段，尚未完成与官方 GUI 的全部功能和界面的 1:1 验收。

## 为什么开发这个项目

在安装 EasyTier 官方 GUI 时，遇到了安全软件识别并报警的情况，影响了安装和使用体验，因此尝试使用 Rust 复刻一个原生 GUI，方便自己维护、构建和排查问题。

安全软件报警本身不等于已经确认官方软件存在恶意行为，本项目也不承诺不会被安全软件报警。开发动机是解决实际使用中的困扰，并探索原生 Rust 界面的实现。

## EasyTier 官方链接

- [EasyTier 官方 GitHub 仓库](https://github.com/EasyTier/EasyTier)
- [EasyTier 官方网站与中文文档](https://easytier.cn/)
- [EasyTier 官方版本发布](https://github.com/EasyTier/EasyTier/releases)

网络协议、组网原理及官方配置说明请优先参考上游文档。感谢 EasyTier 和相关开源项目的贡献者。

## 当前功能

- 创建、编辑、保存、启动、停止和删除网络配置。
- DHCP / 静态虚拟 IPv4、网络名称与密码、初始节点配置。
- TOML 配置文件导入、导出和文本编辑。
- 高级网络选项、监听地址、子网代理、端口转发和 ACL 编辑。
- 节点列表、实时流量、事件日志与本机虚拟网卡状态提示。
- 普通模式、服务模式、远程 RPC 管理、配置服务器和 WireGuard 设备管理入口。
- 中英文切换、系统托盘、后台显示和退出。

部分功能仍需要持续进行手动验收，尤其是 Windows 服务安装、实际 TUN 组网、跨设备通信及 WireGuard 设备管理。请不要将当前测试版视为已经全面验证的正式替代品。

## 运行与测试

当前测试包版本为 `2.7.1-test.3`，内核基于仓库内固定的上游提交。

将整个测试包解压后，运行 `easytier-gui-native.exe`。请保留同目录的 `Packet.dll`、`wintun.dll` 和 `WinDivert64.sys`。

普通 / 服务模式启动时会申请 Windows 管理员权限，请手动确认 UAC 提示。TUN 虚拟网卡的创建和 IP 配置需要相应权限；仅仅连接到其他节点、有少量收发流量，并不代表本机已经能通过虚拟网络通信。

窗口右上角的关闭按钮会将程序隐藏到托盘。左键单击 / 双击托盘图标，或使用托盘菜单“显示”，可恢复窗口；完全退出请使用界面底部或托盘菜单中的“退出”。

更新前请先完全退出旧版。旧版若卡在后台，可尝试再次启动同一个 EXE 恢复窗口；仍无法恢复时，可使用管理员任务管理器结束旧进程后更新。

本仓库不提交测试压缩包和编译产物。可按下方步骤自行构建、打包。

## 获取源码

本项目通过 Git 子模块固定官方源码，`Cargo.toml` 中的内核依赖、构建资源和翻译文件均引用该子模块。

```powershell
git clone --recurse-submodules git@github.com:sun2ot/easytier-gui-rust.git
cd easytier-gui-rust
```

如果克隆时没有获取子模块：

```powershell
git submodule update --init --recursive
```

当前上游基准为 EasyTier `2.7.1`，提交：

```text
42f076f2b1e5bdcf2d6db4afc8ec92605a634619
```

请按照仓库记录的子模块提交构建，不要在未验证兼容性的情况下直接切换到上游最新版本。

## Windows 构建

需要安装：

- Rust MSVC 工具链，Rust 版本至少 `1.95`。
- Visual Studio / Build Tools 2022 的 C++ 桌面开发工具及 Windows SDK。
- Git、PowerShell 和 `curl.exe`。

首次准备依赖：

```powershell
.\scripts\bootstrap.ps1
```

该脚本初始化子模块，并将已固定版本和 SHA-256 的 Protobuf 编译器、libclang 下载到本地 `tools/` 目录。工具不会提交到 Git。当前固定版本为 Protobuf `26.0-rc1` 和 libclang `18.1.1`。

需要代理时可显式传入地址，例如：

```powershell
.\scripts\bootstrap.ps1 -Proxy http://127.0.0.1:7890
```

加载构建环境后编译：

```powershell
. .\scripts\env.ps1
cargo build --locked
```

Debug 程序位于 `target/debug/easytier-gui-native.exe`。Windows 下 Debug 和 Release 均使用 GUI 子系统，双击启动不会额外打开控制台。

生成 Release：

```powershell
. .\scripts\env.ps1
cargo build --release --locked
```

Release 程序位于 `target/release/easytier-gui-native.exe`。`build.rs` 会为对应构建目录准备上游 Windows 运行依赖。

已自行安装 Protobuf / libclang 时，也可以设置 `PROTOC`、`PROTOC_INCLUDE`、`LIBCLANG_PATH` 后构建；`scripts/env.ps1` 优先使用项目内已经准备好的工具，并加载可用的 MSVC 环境。

## 自动化验证

```powershell
. .\scripts\env.ps1
cargo test --locked
.\target\debug\easytier-gui-native.exe --smoke-test
```

当前已有 24 项回归测试，覆盖配置转换与持久化、RPC 生命周期、DHCP 地址分配、TUN 权限检查、网卡就绪状态、托盘事件唤醒、窗口关闭 / 恢复 / 退出，以及后台状态快照合并。

`--smoke-test` 分别验证两个本地节点使用静态地址和 DHCP 建立真实 TCP P2P 连接。该自检采用 **无 TUN 模式**，不能替代 Windows 系统虚拟网卡和跨设备通信测试。

托盘消息测试使用独立的隐藏 Win32 窗口，不操作用户当前运行的应用窗口。

## 打包测试版

```powershell
.\scripts\package-test.ps1
```

默认构建并生成 Debug 测试包，输出到 `dist/`，包括 EXE、Windows 运行依赖、测试说明、许可证和文件 SHA-256 清单。

也可以指定测试版本：

```powershell
.\scripts\package-test.ps1 -TestVersion 2.7.1-test.3
```

具体测试范围见 [测试说明](scripts/test-release-notes.md)。

## 配置与日志

默认数据目录：

```text
%LOCALAPPDATA%\EasyTierNative
```

| 文件或目录 | 用途 |
| --- | --- |
| `preferences.json` | 界面语言、运行模式、当前网络选择 |
| `networks-local.json` | 本地网络配置 |
| `networks-remote-*.json` | 按远程 RPC 地址区分的配置 |
| `networks-service.json` | 服务模式配置 |
| `logs/` | 运行日志 |

网络配置可能包含密码和密钥。反馈问题前请去除敏感内容，不要将真实配置、日志或凭证提交到仓库。

诊断和隔离测试可使用：

```powershell
.\target\debug\easytier-gui-native.exe --data-dir D:\Temp\EasyTierRustTest
```

`--no-elevate` 仅用于明确需要普通权限的诊断或无 TUN 测试；本地 TUN 网络仍会执行权限检查。

## 项目结构

```text
src/         原生界面、配置、后端管理、托盘与状态检查
assets/      应用图标、PrimeIcons 字体及其许可证
scripts/     构建环境、依赖准备、打包与界面对照辅助脚本
upstream/    固定提交的 EasyTier 官方源码子模块
```

`tools/`、`target/`、`dist/` 和 `artifacts/` 均为本地生成目录，不提交到 Git。`scripts/reference*` 与 `scripts/capture-reference.cjs` 仅用于原版前端的辅助界面对照，不参与原生客户端运行；使用它们需要另外准备上游前端和 Playwright 依赖。

## 许可证

本项目代码采用 **LGPL-3.0-or-later**，见 [LICENSE](LICENSE)。

EasyTier 官方内核、图标和其他上游资源保留其原有许可与版权声明。PrimeIcons 字体采用 MIT 许可证，见 [assets/PRIMEICONS-LICENSE](assets/PRIMEICONS-LICENSE)。资源来源与上游提交见 [NOTICE.md](NOTICE.md)。
