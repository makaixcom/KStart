# 开发与发布

面向希望编译或维护 KStart 的开发者。软件介绍和下载见 [README](../README.md)，日常操作见 [使用说明](usage.md)。

## 从源码构建

在 Windows 上安装 [Rust](https://www.rust-lang.org/tools/install) 和 Visual Studio Build Tools 的“使用 C++ 的桌面开发”工作负载（包含 MSVC 和 Windows SDK）。项目使用 Windows API，需要在 Windows 上编译。

```powershell
git clone https://github.com/makaixcom/KStart.git
cd KStart
cargo build --locked --release
```

产物为 `target/release/kstart.exe`。在项目根目录运行主程序，发布时将该 EXE 与 `skin/`、`assets/`、`icons/` 一起复制。`cargo run` 默认运行主程序。

```powershell
cargo test --locked
```

依赖已缓存时可使用 `cargo build --offline` 和 `cargo test --offline`。

## 自动发布 Windows Release

仓库内置 [Windows Release 工作流](../.github/workflows/windows-release.yml)。只需修改 `Cargo.toml` 中 `[package]` 的 `version`，提交并推送到 GitHub 的默认分支；工作流检测到版本号变化后，自动运行测试、编译 x64 发行版、打包、创建同名标签并发布 Release。标签不带 `v`，例如版本 `0.3.4` 对应标签 `0.3.4`。`Cargo.lock` 的工作区版本由 CI 自动同步，本地运行 Cargo 也会同步，无需手动改第二处。

例如，将版本号改为 `0.3.4`，然后正常提交并推送代码，无需运行 `git tag`。若需手动推送标签，也可以在提交代码后执行：

```powershell
git tag 0.3.4
git push origin 0.3.4
```

普通提交未改变版本号时不会自动发布；已有同版本标签（包括历史 `v` 标签）时跳过自动发布，不会移动或覆盖旧标签。发布新版本应递增版本号；带连字符的版本（例如 `0.4.0-beta.1`）会标记为预发布。自动发布只在默认分支运行；修改本地文件尚未提交推送时不会创建标签。测试或打包失败时不会创建自动标签，可在 Actions 中重跑失败的运行。

Release 正文由 [更新说明脚本](../scripts/generate-release-notes.ps1) 自动生成，汇总最近的祖先版本标签到当前标签之间的非合并提交，并附完整比较链接。首个版本汇总全部历史。提交标题使用 `feat: 新增功能`、`fix: 修复问题`（也支持 `bugfix:`）、`perf: 性能优化`、`docs: 文档更新`，会分别归类；支持 `feat(search): 搜索功能` 等作用域。带 `!`（如 `feat!: 调整配置格式`）或正文含 `BREAKING CHANGE:` 的提交单列为不兼容变更。其他提交归入“其他更新”，不会丢失。同一份说明还会完整写入 `version.json` 的 `notes`。已有 Release 会跳过发布，不覆盖正文或附件。

也可以在仓库 **Actions → Windows Release → Run workflow** 手动编译：选择普通分支时只生成可下载的构建产物；选择版本标签时会创建尚未发布的 Release，已有 Release 跳过。工作流使用仓库自带的 `GITHUB_TOKEN`，不需要另填个人令牌；仓库或组织需允许 GitHub Actions 及相应的仓库写入权限。

发行包不会包含开发目录里的 `user/`，首次运行会生成默认数据。工作流上传前会运行 [打包脚本](../scripts/package-windows.ps1)。

参考：[GitHub Actions 触发事件](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows)、[GitHub CLI 发布 Release](https://cli.github.com/manual/gh_release_create)。

## 开发资料

- [项目指南](../AGENTS.md)
- [构建与验证](../.agents/skills/kstart-build-and-verify/SKILL.md)
- [皮肤编写](../.agents/skills/kstart-skin-authoring/SKILL.md)
- [代码与性能维护说明](../docs/optimization-notes.md)

## 程序升级

“高级选项 → 其他”提供“检查升级”设置，位于“KStart 的快捷方式”前。两个选项默认关闭，点击“确定”后保存到 `user/config.ini` 的 `[Advanced]`：`check_updates` 控制启动时后台检查；`auto_install_updates` 控制发现新版本后安静下载、校验、替换并重启。安静升级需同时启用启动检查。仅开启自动检查时，发现新版才展示升级描述；无更新或联网失败不弹窗。手动检查仍展示升级窗口并由用户开始升级。锁定且禁止退出时暂不自动安装。

在“关于本软件”中点击“检查升级”，查看 GitHub 最新正式 Release 的版本和更新说明，再点击“开始升级”。主程序显示说明和真实下载进度，`kstart.exe` 的临时副本以 `--update-job` 模式负责流式下载 Windows x64 ZIP、SHA256 校验、安全解压、文件替换和重启；运行时不使用 PowerShell、批处理或命令解释器。主程序只在更新包准备成功后才退出；升级程序持有主程序进程句柄，确认退出后再安装。

主程序将自身复制到系统临时目录，以升级模式运行；该模式在读取用户配置、创建窗口、注册热键及同步开机启动项之前处理并退出。发行包只有一个 EXE。每个文件使用同目录临时文件改名完成替换，不备份旧文件、不生成事务清单、不回滚；覆盖或重启失败时报告具体原因，已经替换的文件保持新版，可手动重新解压完整发行包修复。`user/` 数据不参与替换。任务记录和错误日志保留在系统临时目录的 `kstart-update-*` 中。安装目录需要可写，网络请求使用系统 WinHTTP、代理和证书校验。安装前检查同路径多实例占用，成功覆盖后移除安装目录中的历史 `kstart-updater.exe`。

0.3.14 及更早的升级器要求发行包包含独立升级程序，不能直接安装新的单 EXE 包。首次迁移需完整退出所有实例，手动解压覆盖并删除旧升级器，此后使用单程序自升级。

版本号由 `Cargo.toml` 的 `package.version` 在编译时内置，无需另存配置。发布只需修改这个版本号并提交推送到默认分支，自动生成同名无 `v` 标签。打包脚本会检查标签与源码版本一致。Release 应携带 `KStart-0.3.4-windows-x64.zip`、同名 `.zip.sha256` 和 `version.json`，现有发布工作流会生成这些文件。生成版本文件前会核对 ZIP、校验文件与版本；版本文件中的升级描述与 Release 正文使用完全相同的更新说明。

客户端读取固定地址 `https://github.com/makaixcom/KStart/releases/latest/download/version.json`，不查询 GitHub Releases API。版本文件包含 `version`、`notes`、`download_url`、`sha256` 和 `release_url`。窗口展示当前版本、最新版本和可滚动、可选择复制的完整升级描述，并提供查看 Release 页面入口；只在远端三段数字版本更高时启用“开始升级”。草稿和预发布不参与，历史带 `v` 的版本仍兼容识别。网络失败、文件缺失、JSON 或字段无效会明确报错，不会误报已是最新版本。首次发布带此功能的正式版前，固定地址尚无版本文件时需要手动下载。

原生升级引擎和独立进程验证：`cargo test --offline --all-targets -- --test-threads=1`，覆盖短路径、中文路径、ZIP 越界、用户数据保护、文件占用、SHA256、并发升级锁、覆盖失败不回滚和重启失败不回滚；版本文件与附件一致性验证：`pwsh -File scripts/test-version-metadata.ps1`；自动发布规则验证：`pwsh -File scripts/test-release-version.ps1`。`scripts/` 中保留的是 GitHub Actions 构建发布工具，不随程序运行。原生升级窗口回归：设置 `KSTART_UPDATE_UI=1` 后运行 `cargo test --offline --bin kstart update::tests -- --test-threads=1`，覆盖长中文描述、版本比较、失败状态、消息循环及窗口缩放。可设置 `KSTART_UPDATE_SHOT` 为截图输出绝对路径。
