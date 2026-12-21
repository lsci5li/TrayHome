<p align="center"><img src="assets/icon.svg" width="88" alt="TrayHome"></p>

<h1 align="center">TrayHome</h1>

<p align="center">把 Windows 11 任务栏里的通知图标按用途分组。</p>
<p align="center">Group Windows 11 tray icons into collapsible folders.</p>

<p align="center">
  <a href="https://github.com/lsci5li/TrayHome/releases/latest/download/TrayHome-win-x64.zip"><b>下载 Windows x64 最新版</b></a> ·
  <a href="docs/guide.zh-CN.md">使用说明</a> ·
  <a href="README.en.md">English</a> ·
  <a href="https://github.com/lsci5li/TrayHome/issues">反馈问题</a>
</p>

## 把常驻应用收进文件夹

例如，创建一个「音乐」分组，把播放器、音效和录音软件的托盘图标拖进去。单击 🎵 可以展开分组，原应用仍负责处理图标点击和右键菜单。

| 外观设置与任务栏预览 | 可编辑的图标库 |
| --- | --- |
| ![外观设置](docs/appearance.png) | ![图标库](docs/icons.png) |

- **分组与排序**　拖动图标调整归属，按应用名称或标识自动分类。手动指定的归属优先。
- **外观与快捷键**　从 30 个初始图标中选择，也可以添加 Emoji、导入图片或给分组设置全局快捷键。
- **本地配置**　自动保留最近 10 份配置快照，支持 JSON 导入和导出。

## 开始使用

1. 下载 [Windows x64 便携包](https://github.com/lsci5li/TrayHome/releases/latest/download/TrayHome-win-x64.zip)，完整解压到可写目录。保留同目录的 `trayhome_shell.dll`。
2. 双击 `TrayHome.exe`，右键通知区域内的 TrayHome 图标，选择 **新建分组**。找不到图标时，先展开系统隐藏区。
3. 在原生模式下，把应用的托盘图标拖到新建的分组上。单击 TrayHome 自己的图标可打开设置。

**切换托盘工具**　导出配置，关闭原工具的登录自启并停用它，在任务管理器重启「Windows 资源管理器」，再从新目录启动。可在「配置管理」中导入 JSON。仅退出程序可能让旧 DLL 继续留在 Explorer 中。

## 兼容性与排障

支持目标为 Windows 11 x64，完整设置界面需要 Microsoft Edge WebView2 Runtime。没有提供 ARM64 原生 DLL。

| 工作模式 | 可用功能 |
| --- | --- |
| 原生模式 | 通过 XAML Diagnostics 将随包提供的 DLL 加载到 Explorer，支持任务栏分组、拖放和展开面板。 |
| 兼容菜单 | 遇到部分不受支持的布局时自动启用。从托盘右键菜单管理分组，原图标继续显示。 |

v0.1.0 增加了对 24H2 中部分 Grid 布局的适配。独立 Windows XAML 测试已通过，**Build 26100.7840 的真实任务栏仍待复测**。系统补丁、显示器配置和其他任务栏修改工具均可能影响结果。

如果启动异常，请在 **运行状态** 查看启动器版本、运行版本和工作模式。需要反馈时请使用 [兼容性问题模板](https://github.com/lsci5li/TrayHome/issues/new?template=compatibility.yml)。诊断文件可包含应用信息和本地路径，请先脱敏。

## 自动发布

每次推送到 `main` 后，GitHub Actions 会按顺序测试并构建 Windows x64 便携包。测试或打包失败时保留上一个正式版。发布时从最新的正式版本标签递增补丁号，版本号只写入构建环境，不会产生额外提交。

[查看发布进度](https://github.com/lsci5li/TrayHome/actions/workflows/release.yml) · [历史版本和更新说明](https://github.com/lsci5li/TrayHome/releases)

## 从源码构建

准备 x64 Windows、Rust 1.93+、Visual Studio C++ Build Tools 和 Windows SDK。项目默认使用 MSVC 目标。

```powershell
rustup target add x86_64-pc-windows-msvc
cargo test --locked
cargo test --release --locked --features xaml-smoke --lib isolated_xaml_layouts
cargo build --release --locked
```

将 `target/x86_64-pc-windows-msvc/release` 中的 `trayhome.exe` 和 `trayhome_shell.dll` 放在同一目录。设置页面随 Rust 程序编译，无需单独构建。

[MIT + NO CLAUDE 许可证（MITNC-1.0）](LICENSE) · [更新记录](CHANGELOG.md) · [下载校验值](https://github.com/lsci5li/TrayHome/releases/latest/download/SHA256SUMS.txt)
