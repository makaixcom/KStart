# KStart

**KStart 是一个 Windows 桌面快捷启动工具。** 把常用的软件、文件夹、网址和系统功能收进一个小面板，按分类整理，点击就能打开，不必在桌面和开始菜单里到处找。

如果你用过经典的「音速启动 / VStart」，这里有熟悉的分类面板和换肤体验；第一次接触也可以把它当作一个能整理、搜索快捷方式的小工具。

## 能做什么

- **整理常用入口**：按用途建立分类和栏目，例如工作软件、常用文档、游戏和网站。
- **快速添加和打开**：把文件或 Windows 快捷方式拖进面板，点击即可启动，也能搜索或设置快捷键。
- **换成喜欢的样子**：内置多款皮肤，可以预览和切换；面板支持靠边隐藏和托盘使用。
- **处理日常小事**：添加“我的电脑”等系统功能，设置计划提醒和批处理任务。

## 下载与开始使用

1. 到 [Releases 下载页面](https://github.com/makaixcom/KStart/releases) 下载 `KStart-版本号-windows-x64.zip`。
2. **完整解压**到一个可以读写的文件夹，运行里面的 `kstart.exe`。无需安装；请保留同目录的资源文件。
3. 把常用软件的快捷方式拖进面板，开始使用。右键分类、栏目或快捷方式，可以找到对应的管理操作。

想换外观，可以在主菜单打开“皮肤管理器”；想找某个快捷方式，可以使用搜索框。

你的分类、快捷方式和设置保存在程序目录下的 `user/` 文件夹。备份或手动升级时，请保留它。程序内也可以通过“关于本软件 → 检查升级”更新。升级功能已合并到 `kstart.exe`，由其临时副本完成退出后的覆盖与重启，不再备份或回滚。由 0.3.14 及更早版本迁移时，请先完整退出所有 KStart，手动解压新版覆盖一次，并删除旧的 `kstart-updater.exe`。

## 从源码运行与打包

在 Windows 上安装 [Rust](https://www.rust-lang.org/tools/install) 和 Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载（包含 MSVC 和 Windows SDK）。以下命令均在项目根目录的 PowerShell 中执行。

运行主程序：

```powershell
cargo run --locked
```

编译并运行发行版：

```powershell
cargo run --locked --release
```

打包 Windows x64 发行包（先编译主程序）：

```powershell
rustup target add x86_64-pc-windows-msvc
cargo build --locked --release --bins --target x86_64-pc-windows-msvc
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"').Matches.Groups[1].Value
powershell -NoProfile -ExecutionPolicy Bypass -File scripts/package-windows.ps1 -Version $version
```

脚本从 `Cargo.toml` 读取的版本号用于包名，产物为 `dist/KStart-版本号-windows-x64.zip` 和同名 `.zip.sha256` 校验文件。发行包包含主程序、升级程序及 `skin/`、`assets/`、`icons/` 等公共资源，不包含本地 `user/` 数据；首次运行时会生成默认数据。完整发布流程见 [开发与发布](docs/development.md)。

## 为什么做这个项目

快速启动是我儿时很喜欢的软件。因为原版长期没有更新，在 Windows 11 上的使用体验也受到影响，所以有了这个项目。

希望用现在的技术，延续那个熟悉、顺手的桌面小工具。

## 更多资料与反馈

- [使用说明](https://github.com/makaixcom/KStart/blob/main/docs/usage.md)：快捷方式管理、导入导出、皮肤和备份。
- [开发与发布](https://github.com/makaixcom/KStart/blob/main/docs/development.md)：源码构建、测试、版本发布和升级机制。项目使用 Rust、Win32 和 GDI。
- [反馈问题或建议](https://github.com/makaixcom/KStart/issues)。

感谢原版快速启动及皮肤作者。第三方皮肤、图标等素材的权利归原作者所有，使用和再分发请遵守各自授权；皮肤包内保留了原作者说明。
