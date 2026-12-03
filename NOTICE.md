# 资源与上游来源

本项目是独立维护的 EasyTier 原生 Rust GUI 实现，不属于 EasyTier 官方发布。

## EasyTier

- 项目：<https://github.com/EasyTier/EasyTier>
- 固定提交：`42f076f2b1e5bdcf2d6db4afc8ec92605a634619`
- 本地来源：`upstream/` Git 子模块。
- 原生组网内核通过 `upstream/easytier`、`upstream/easytier-core` 复用。
- 中英文翻译在编译时引用上游 `easytier-web/frontend-lib/src/locales/`。
- `assets/icon.png` 来自上游 `easytier-gui/src-tauri/icons/icon.png`。
- Windows 可执行文件图标来自上游 `easytier-gui/src-tauri/icons/icon.ico`。
- `LICENSE` 保留了上游提供的 GNU Lesser General Public License v3 文本。

`build.rs` 从上游固定提交的 `easytier/third_party/` 复制对应架构的运行文件。生成的测试包中，`Packet.dll`、`wintun.dll`、`WinDivert64.sys` 均来自该目录；这些第三方文件保留各自原有的许可及版权，不能将本项目的许可证解释为对其重新授权。

## PrimeIcons

- 项目：<https://github.com/primefaces/primeicons>
- 版本：`7.0.0`。
- 文件：`assets/primeicons.ttf`。
- 许可证：MIT，原始文本见 `assets/PRIMEICONS-LICENSE`。

应用使用可用的系统字体显示中文，仓库和测试包不分发 Windows 系统字体。

其他 Rust 依赖的版本固定在 `Cargo.lock` 中，分别遵循各依赖项目的许可证。
