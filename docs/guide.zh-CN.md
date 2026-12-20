# TrayHome 0.1.0 · Windows 11 x64

## 首次使用

请将整个 ZIP 解压到可写目录，双击 TrayHome.exe。完整设置界面需要系统 WebView2 Runtime。程序会把 trayhome_shell.dll 加载到 Explorer。若有其他同类托盘工具正在运行，请先保存配置、关闭其自启并停用，重启 Windows 资源管理器后再运行 TrayHome。

TrayHome 使用独立的 %LOCALAPPDATA%\TrayHome 配置目录。要沿用已有配置，请先导出 JSON，再在「配置管理」导入、核对并保存。导入时请留意登录自启和快捷键设置。

## 选择操作方式

启动时自动检查主任务栏。下文的箭头、拖放、折叠和隐藏原图标属于原生模式。识别到经典工具栏或部分不支持的 XAML 布局时，软件改用兼容菜单。两种模式均可从托盘的 TrayHome 图标进入设置和新建分组。

兼容菜单的操作步骤如下。

1. 右键 TrayHome 图标新建分组。再次右键，选择「兼容模式 · 管理分组」。
2. 在「分配图标」中选择应用，再选目标分组或「移出分组」。选择分组内的应用可尝试执行原图标默认操作。删除分组需要确认。
3. 菜单保留 Windows 原图标，应用右键菜单仍从原图标打开。此模式没有独立箭头、拖放或原生面板。仅列出 Windows 辅助功能能读取的项目，未显示的图标可先展开系统隐藏区再试。部分应用不提供默认操作。
4. 菜单按当前配置显示归属，不受原生模式「恢复上次分类」开关影响。若系统缺少稳定标识，会用完整提示名作为配置键，导出 JSON 时注意隐私。提示名变化后可能要重新分配，无法区分的重复项不允许分配。

## 24H2 实机复测

1. 启动约 20 秒后打开「设置 → 运行状态」，点击「重新检测」。确认启动器与运行版本均为 0.1.0，记录是否显示「原生托盘模式」。
2. 点击「导出控件树」，确认更新 DLL 所在目录的 trayhome-tree.txt。此操作仅向已连接、版本相同的模块请求数据。重复导出会更新同名文件。检查 layout、insertion、Grid.columns、child、span 和 HRESULT。若仍是兼容菜单，请连同 trayhome-errors.log（如有）一起反馈。分享前检查个人路径和应用信息。
3. 如果成功进入原生模式，分别测试左右分组、图标移入和移出、隐藏区、重启资源管理器、双屏缩放以及停用后位置恢复。注意 insertion=true 仅表示找到了可用插入点，仍需检查真实交互。

## 测试与反馈

测试目标包括 21H2（22000）、22H2（22621）、23H2（22631）、24H2（26100）、25H2（26200）、26H1（28000）和 26H2（26300）。同版本不同补丁可能有不同的托盘结构。此包只含 x64 二进制，未提供 ARM64 原生 DLL。具体兼容性取决于任务栏布局。24H2 Build 26100.7840 的真实任务栏仍待复测。

- 在「运行状态」可查看系统版本、运行版本、经典工具栏和应用图标数，也可以在终端执行 TrayHome.exe --probe。UI Automation 数量只表示辅助功能当前可见的图标，已由分组隐藏的图标可能不在其中。分享截图前请遮住个人路径。
- 建议每台机器先测启动与新建，再测主托盘及隐藏区各一个图标、移出、重启资源管理器后恢复、停用。双屏机器另测主副屏不同缩放。
- 如有异常，请保留系统内部版本、操作步骤、探测结果和软件目录内的 trayhome-errors.log（若有）。原生模式可以另运行 TrayHome.exe --inspect 获取 trayhome-tree.txt。此命令可能加载诊断 DLL，兼容菜单无需运行。


TrayHome 在 Windows 11 主任务栏的通知区域增加可拖放的分组。分类使用 Explorer 的原生通知图标数据模型和控件模板，应用继续处理自己的图标、点击和右键菜单。

## 使用

1. 解压便携包，双击 `TrayHome.exe`。保留整个目录及其所有 DLL。
2. 在通知区域右键 TrayHome 软件图标，选择「新建分组」。窗口在主屏幕右下方打开，名称最多 16 个字符。如果 Windows 将软件图标放入隐藏区，可以在那里使用右键菜单。
3. 把主托盘、Windows 隐藏区或其他分组的图标拖到目标箭头。悬停会高亮并展开目标，Esc 可取消当前拖放。将图标从分类拖到外部会立即取消其归属。
4. 单击分组箭头展开圆角面板，点击外部收起。悬停看名称，右键箭头可重命名或打开该分类的设置。重命名可用 Enter 保存或 Esc 取消。面板随图标数量加宽，默认每行五个，可调整为 1 至 10 个。超过两行时可滚动。右上角的 × 会先确认，删除后其中图标返回 Windows 托盘。
5. 在主托盘内拖动分组箭头可排序，也可以将它移到已显示的应用图标前面或后面。拖到 Windows 隐藏图标箭头时会取消这次移动。
6. 从 TrayHome 自己的托盘菜单停用，或运行 `TrayHome.exe --stop`。停用会将图标交回 Windows 托盘。下次启用默认恢复分类和归属。

## 新版设置

左键单击 TrayHome 软件图标，或运行 `TrayHome.exe --settings`。设置窗口使用 Microsoft Edge WebView2 Runtime，加载器已静态链接。缺少运行环境或启动失败时会尝试打开旧式设置。右键菜单的快速新建和重命名保留原有小窗口。

修改先进入草稿，点击「保存设置」后写入共享配置。若另一个窗口已修改配置，先导出草稿，再撤销修改重新读取。

- 外观设置提供浅色、深色、跟随系统和模拟任务栏预览。预览用示例应用，实际字形、底色和透明效果以 Windows 渲染为准。图标大小 12–26，面板额外间距 0–16，背景不透明度 30%–100%。跟随系统且只降低透明度时使用中性灰底，也可指定底色。
- 图标库提供「全部」「收藏」「最近使用」。初始 30 个 Emoji 对应文件、音乐、AI、游戏、视频、聊天等常用分类，默认图标为彩色 📁。
- 选中图标后，点击「已选择」右侧的名称即可编辑。按 Enter 或点击别处确认，按 Esc 取消本次编辑，最后点击「保存设置」。只修改图标库名称，分类名称保持不变。新增 Emoji 和导入图片共用「自定义图标1、2、3…」编号，跳过已有名称。
- 一次粘贴 1–5 个 Emoji，可以连续输入或用空格分隔。组合表情按一个图标计算，重复项自动跳过。图片仍支持 8 MiB 以内的 PNG、JPG、BMP、GIF，转换为 32×32 静态缩略图。
- 点击「批量管理」可多选或全选当前列表。删除会同步清理收藏和最近使用。删除正在使用的图标时会提示受影响的分类。保存前可撤销修改，保存后可从配置管理恢复历史。
- 分类管理可拖动排序、调整托盘左右位置、单独设置图标、颜色与快捷键。选择「继承」恢复默认图标。常规设置可统一管理快捷键，支持 Ctrl、Ctrl + Alt、Ctrl + Shift、Alt + Shift 搭配数字或字母，例如 Ctrl + 1。全局快捷键可能占用其他应用的同名组合。快捷键在后台运行时生效，兼容模式打开该分类菜单。提示占用时请更换组合。
- 应用与规则列出可唯一识别的应用及已保存记录。按应用名称或标识包含的关键词匹配，忽略大小写，按第一条命中规则处理。手动分组和移出优先。选择「按规则归类」取消例外。应用提示名可能变化，未识别的图标可展开隐藏区后刷新。关闭恢复上次分类只影响原生模式的已保存归属，自动规则独立生效。
- 配置管理可导出当前草稿。JSON 导入和历史恢复都需要保存才生效。已有配置每次修改前会在 %LOCALAPPDATA%\TrayHome\history 保留快照，最多 10 份。配置和备份可包含本地路径及应用提示文字，分享前请检查。
- 运行状态展示 Windows 构建号、实际加载版本、工作模式、UI Automation 识别数量及连接异常。重新检测只读取状态，导出控件树需另行确认。

- 配置位于 `%LOCALAPPDATA%\TrayHome\settings.json`，与便携包解压位置无关。更新前的有效配置保存在 `settings.json.bak`。主文件损坏时会保留损坏文件并尝试从备份恢复。
- 设置支持 JSON 导入和导出。导入会先确认替换当前配置。
- 开机自启通过 Windows 当前用户的 Run 项执行。移动便携目录后，从新目录启动一次可以刷新登记的启动路径。
- 图标归属优先使用 Windows 记录中的 GUID 或可执行文件路径与 UID。动态提示文本用于辅助匹配，无法唯一识别的同名图标只在当前会话分组。
- 托盘后台接收 Explorer 重建通知并重新连接。Explorer 创建隐藏区后，已保存的归属会恢复。

TrayHome 软件图标和它自己的通知区图标均来自 源码中的 assets/icon.svg。分类中的应用使用各自的原生图标。

## 兼容性与命令


```powershell
TrayHome.exe --version
TrayHome.exe --status
TrayHome.exe --probe
TrayHome.exe --menu
TrayHome.exe --settings
TrayHome.exe --stop
```

状态会显示启动器版本、Explorer 中的运行版本、DLL 路径和配置路径。Windows 在当前 Explorer 进程退出前保留诊断 DLL。版本不一致时，Explorer 刷新后启用新版。

相关接口见 [Windows 通知区](https://learn.microsoft.com/en-us/windows/win32/shell/notification-area)、[XAML Diagnostics](https://learn.microsoft.com/en-us/windows/win32/api/_xaml_diagnostics/) 和 [自启注册项](https://learn.microsoft.com/en-us/windows/win32/setupapi/run-and-runonce-registry-keys)。

## 构建与测试

在源码目录使用 Rust 1.93 或更新版本、x86_64-pc-windows-msvc 目标和 Visual Studio C++ Build Tools 及 Windows SDK。也可使用 rust-lld 与对应的 x64 CRT、UCRT 和 Windows 导入库。项目的 .cargo/config.toml 默认选择 MSVC 目标并静态链接 CRT。WebView2 加载器由 webview2-com-sys 在 MSVC 目标下静态链接。XAML 绑定来自本机 System32\WinMetadata。

~~~powershell
cargo test --locked
cargo test --release --locked --features xaml-smoke --lib isolated_xaml_layouts
cargo clippy --locked --all-targets -- -D warnings
cargo build --release --locked
~~~

从 target\x86_64-pc-windows-msvc\release 取 trayhome.exe 和 trayhome_shell.dll。界面资源由 Rust 在编译时读取 ui 目录，无需单独构建设置程序。本项目采用 [MIT + NO CLAUDE 许可证（MITNC-1.0）](../LICENSE)。发布包的 LICENSE 还包含第三方声明。
