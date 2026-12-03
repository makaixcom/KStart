# KStart

基于 Rust、Win32 和 GDI 的 Windows 桌面启动器，复刻经典「音速启动 / VStart」的使用方式与皮肤界面。

音速启动是我儿时很喜欢的软件。因为原版长期没有更新，在 Windows 11 上的使用体验也受到影响，所以有了这个项目。

## 功能

- 分类与栏目管理，文件、文件夹、网址和系统功能快捷方式。
- 拖入文件和 Windows 快捷方式，框选、多选、拖动排序及跨栏目移动。
- 按标题、路径或加入当前栏目的时间排序，支持升序和降序。
- 批量删除、修改目录、替换图标和设置运行后最小化。
- 搜索和导入 `.lnk`、`.url`，导出 Windows 快捷方式和完整 KStart 配置包。
- 搜索、全局热键、托盘、靠边隐藏及高级设置。
- 本地皮肤切换、等比预览、作者说明和皮肤删除。网络皮肤页暂待开发。

## 下载与使用

在 [Releases](https://github.com/makaixcom/KStart/releases) 下载 `KStart-版本号-windows-x64.zip`，完整解压后运行 `kstart.exe`。程序需要同目录的皮肤和资源文件，不能只复制一个 EXE。

```text
KStart/
├─ kstart.exe
├─ kstart-updater.exe
├─ skin/          皮肤包
├─ assets/        内置公共资源
├─ icons/         公共图标
└─ user/          首次运行时自动生成的配置、快捷方式和缓存
```

将目录放在当前用户有写入权限的位置。升级前备份原目录的 `user/`，解压新版本时保留该目录。

右键快捷方式列表的空白处，可以打开快捷方式排序、批量操作/导出/导入及修改栏目标题窗口。

“添加时间”表示条目加入**当前栏目**的时间；跨栏目移动、粘贴和导入会重新记录。同栏内排序或修改资料不会重记。旧版数据没有历史入栏时间，升级后以原有显示顺序作为基准。

导出时会保存完整的 `*.kstart.json` 配置包，并为文件、文件夹和网址生成 `.lnk` / `.url`。恢复图标、备注、文字颜色等完整设置时，在导入页将搜索类型切换为 `*.kstart.json`。导入目标始终是打开管理窗口时的栏目。

## 从源码构建

在 Windows 上安装 [Rust](https://www.rust-lang.org/tools/install) 和 Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载（包含 MSVC 和 Windows SDK）。项目使用 Windows API，需要在 Windows 上编译。

```powershell
git clone https://github.com/makaixcom/KStart.git
cd KStart
cargo build --locked --release
```

产物为 `target/release/kstart.exe` 和 `target/release/kstart-updater.exe`。在项目根目录运行主程序，发布时将两个 EXE 与 `skin/`、`assets/`、`icons/` 一起复制；不能遗漏独立升级程序。`cargo run` 默认运行主程序。

```powershell
cargo test --locked
```

依赖已缓存时可使用 `cargo build --offline` 和 `cargo test --offline`。

## 自动发布 Windows Release

仓库内置 [Windows Release 工作流](.github/workflows/windows-release.yml)。只需修改 `Cargo.toml` 中 `[package]` 的 `version`，提交并推送到 GitHub 的默认分支；工作流检测到版本号变化后，自动运行测试、编译 x64 发行版、打包、创建同名标签并发布 Release。标签不带 `v`，例如版本 `0.3.4` 对应标签 `0.3.4`。`Cargo.lock` 的工作区版本由 CI 自动同步，本地运行 Cargo 也会同步，无需手动改第二处。

例如，将版本号改为 `0.3.4`，然后正常提交并推送代码，无需运行 `git tag`。若需手动推送标签，也可以在提交代码后执行：

```powershell
git tag 0.3.4
git push origin 0.3.4
```

普通提交未改变版本号时不会自动发布；已有同版本标签（包括历史 `v` 标签）时跳过自动发布，不会移动或覆盖旧标签。发布新版本应递增版本号；带连字符的版本（例如 `0.4.0-beta.1`）会标记为预发布。自动发布只在默认分支运行；修改本地文件尚未提交推送时不会创建标签。测试或打包失败时不会创建自动标签，可在 Actions 中重跑失败的运行。

Release 正文由 [更新说明脚本](scripts/generate-release-notes.ps1) 自动生成，汇总最近的祖先版本标签到当前标签之间的非合并提交，并附完整比较链接。首个版本汇总全部历史。提交标题使用 `feat: 新增功能`、`fix: 修复问题`（也支持 `bugfix:`）、`perf: 性能优化`、`docs: 文档更新`，会分别归类；支持 `feat(search): 搜索功能` 等作用域。带 `!`（如 `feat!: 调整配置格式`）或正文含 `BREAKING CHANGE:` 的提交单列为不兼容变更。其他提交归入“其他更新”，不会丢失。同一份说明还会完整写入 `version.json` 的 `notes`。已有 Release 会跳过发布，不覆盖正文或附件。

也可以在仓库 **Actions → Windows Release → Run workflow** 手动编译：选择普通分支时只生成可下载的构建产物；选择版本标签时会创建尚未发布的 Release，已有 Release 跳过。工作流使用仓库自带的 `GITHUB_TOKEN`，不需要另填个人令牌；仓库或组织需允许 GitHub Actions 及相应的仓库写入权限。

发行包不会包含开发目录里的 `user/`，首次运行会生成默认数据。工作流上传前会运行 [打包脚本](scripts/package-windows.ps1)。

参考：[GitHub Actions 触发事件](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)、[GitHub CLI 发布 Release](https://cli.github.com/manual/gh_release_create)。

## 皮肤与数据

皮肤位于 `skin/<皮肤目录名>/`，每款皮肤包含 `Setup.ini` 以及对应的位图和图标。预览图优先使用 `<皮肤目录名>.gif`，其次为 `Pre.gif`；作者、时间和描述从 `Pre.txt` 读取，兼容 UTF-8 与 GBK。

运行期数据集中保存在 `user/`：

| 文件或目录 | 内容 |
| --- | --- |
| `config.ini` | 窗口、高级设置、热键和字体等配置 |
| `data.json` | 类别、栏目及快捷方式 |
| `plan.json` | 计划任务、批处理步骤及执行记录 |

图标只保存来源路径，直接读取原文件；`.lnk` 读取目标程序图标，不向磁盘写入图标缓存。

主界面底部文件夹图标用于新建普通栏目，确认后保存并展开新栏目；文件夹/网址栏目暂不开放。栏目标题按输入原文保存、显示和编辑，保留符号及首尾空格，不自动添加装饰符号。删除栏目时需要确认，可删除最后一个栏目；空类别再次添加快捷方式时自动创建默认栏目。

计划任务由 KStart 在运行期间调度，支持每天、每周、每月、每年、准确时间、间隔、倒计时、启动/退出和网络连通状态变化；支持提醒、批处理与毫秒延时，不支持农历。间隔及倒计时的时间框表示时长（时:分:秒）。提醒内容最多 500 字，可选 60 秒自动关闭、播放声音，支持声音文件选择与试听；声音只保存来源路径。提醒窗口独立显示，不阻塞其他计划任务。

栏目标题左侧的放大镜用于搜索该栏目，每个栏目均可点击。栏目标题右键可新建、排序、移动/复制、改名、删除栏目，并为该栏目单独设置图标、标题、横排和间距；分类右键提供左移、右移和删除，两种标题菜单均不提供加密。移动/复制窗口选择目标分类后再确认，取消不修改数据。拖动快捷方式悬停在分类或栏目上会立即激活目标，松手时才移动原图标，Esc 可取消拖动。

主界面搜索框使用原生文本控件，支持 Home/End、Shift 选中、Ctrl+A/C/X/V/Z 和 Delete，回车按所选模式搜索；在搜索框中按 Ctrl+A 只全选文字。

## 开发资料

- [项目指南](AGENTS.md)
- [构建与验证](.agents/skills/kstart-build-and-verify/SKILL.md)
- [皮肤编写](.agents/skills/kstart-skin-authoring/SKILL.md)
- [代码与性能维护说明](docs/optimization-notes.md)

## 致谢

感谢原版音速启动及皮肤作者。本仓库保留皮肤包自带的作者说明；其中的第三方皮肤、图标及其他素材权利归原作者所有，使用或再分发时请遵守各自授权。
## 程序升级

“高级选项 → 其他”提供“检查升级”设置，位于“KStart 的快捷方式”前。两个选项默认关闭，点击“确定”后保存到 `user/config.ini` 的 `[Advanced]`：`check_updates` 控制启动时后台检查；`auto_install_updates` 控制发现新版本后安静下载、校验、替换并重启。安静升级需同时启用启动检查。仅开启自动检查时，发现新版才展示升级描述；无更新或联网失败不弹窗。手动检查仍展示升级窗口并由用户开始升级。锁定且禁止退出时暂不自动安装。

在“关于本软件”中点击“检查升级”，查看 GitHub 最新正式 Release 的版本和更新说明，再点击“开始升级”。主程序显示说明和真实下载进度，独立的 Rust 原生程序 `kstart-updater.exe` 负责流式下载 Windows x64 ZIP、SHA256 校验、安全解压、备份、文件替换和重启；运行时不使用 PowerShell、批处理或命令解释器。主程序只在更新包准备成功后才退出；升级程序持有主程序进程句柄，确认退出后再安装。

升级程序先复制到系统临时目录运行，因此安装目录中的主程序和升级程序都能更新。每个文件使用同目录临时文件改名完成替换，安装或重启失败时按逆序恢复；`user/` 数据不参与替换。旧文件、事务清单和错误日志保留在系统临时目录的 `kstart-update-*` 中。安装目录需要可写，网络请求使用系统 WinHTTP、代理和证书校验。发行包必须包含两个 EXE；缺少独立升级程序时会提示完整解压新版发行包。

版本号由 `Cargo.toml` 的 `package.version` 在编译时内置，无需另存配置。发布只需修改这个版本号并提交推送到默认分支，自动生成同名无 `v` 标签。打包脚本会检查标签与源码版本一致。Release 应携带 `KStart-0.3.4-windows-x64.zip`、同名 `.zip.sha256` 和 `version.json`，现有发布工作流会生成这些文件。生成版本文件前会核对 ZIP、校验文件与版本；版本文件中的升级描述与 Release 正文使用完全相同的更新说明。

客户端读取固定地址 `https://github.com/makaixcom/KStart/releases/latest/download/version.json`，不查询 GitHub Releases API。版本文件包含 `version`、`notes`、`download_url`、`sha256` 和 `release_url`。窗口展示当前版本、最新版本和可滚动、可选择复制的完整升级描述，并提供查看 Release 页面入口；只在远端三段数字版本更高时启用“开始升级”。草稿和预发布不参与，历史带 `v` 的版本仍兼容识别。网络失败、文件缺失、JSON 或字段无效会明确报错，不会误报已是最新版本。首次发布带此功能的正式版前，固定地址尚无版本文件时需要手动下载。

原生升级引擎和独立进程验证：`cargo test --offline --all-targets -- --test-threads=1`，覆盖短路径、中文路径、ZIP 越界、用户数据保护、文件占用、SHA256、并发升级锁和失败恢复；版本文件与附件一致性验证：`pwsh -File scripts/test-version-metadata.ps1`；自动发布规则验证：`pwsh -File scripts/test-release-version.ps1`。`scripts/` 中保留的是 GitHub Actions 构建发布工具，不随程序运行。原生升级窗口回归：设置 `KSTART_UPDATE_UI=1` 后运行 `cargo test --offline --bin kstart update::tests -- --test-threads=1`，覆盖长中文描述、版本比较、失败状态、消息循环及窗口缩放。可设置 `KSTART_UPDATE_SHOT` 为截图输出绝对路径。
