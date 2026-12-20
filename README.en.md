# TrayHome for Windows 11

[Download v0.1.0 for x64](https://github.com/lsci5li/TrayHome/releases/download/v0.1.0/TrayHome-v0.1.0-win-x64.zip) · [中文](README.md) · [Report an issue](https://github.com/lsci5li/TrayHome/issues)

TrayHome groups notification icons into collapsible folders on the primary Windows 11 taskbar. The settings interface is in Simplified Chinese.

![TrayHome appearance settings](docs/appearance.png)

1. Extract the ZIP into a writable folder. Keep `TrayHome.exe` and `trayhome_shell.dll` together.
2. Run `TrayHome.exe`. Right-click its tray icon and choose **新建分组** to create a group.
3. In native mode, drag notification icons into the group. Click the group to expand it. Open settings by clicking the TrayHome icon.

Native mode loads the bundled DLL into Windows Explorer via XAML Diagnostics. Changes to the Windows taskbar can affect compatibility. On some unsupported layouts, TrayHome uses a fallback menu and leaves the original icons visible. The settings interface requires Microsoft Edge WebView2 Runtime.

Before upgrading, save your settings, disable TrayHome and restart Windows Explorer from Task Manager. Launch the new copy from a separate folder. Configurations are stored under `%LOCALAPPDATA%\TrayHome`.

The 24H2 Grid layout change has passed isolated XAML tests. Verification on a live 26100.7840 taskbar is pending. Please redact personal paths and app information before sharing diagnostics.

## Build

Use Rust 1.93 or later with the x64 MSVC target, Visual Studio C++ Build Tools and Windows SDK. Run `cargo test --locked` and `cargo build --release --locked` from the repository root.

TrayHome uses the [MIT + NO CLAUDE License (MITNC-1.0)](LICENSE). Distribution notices are in the release archive.
