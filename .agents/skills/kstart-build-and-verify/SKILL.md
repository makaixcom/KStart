---
name: kstart-build-and-verify
description: 编译 KStart、导出离线界面截图，或验证 Win32 缩放、裁剪、菜单、搜索和对话框交互时使用。
---

# KStart 构建与验证

核对当前任务适用的 [Win32 / GDI 安全规范](../../rules/01-rust-win32-safety.md) 和 [UI、皮肤与数据规范](../../rules/02-ui-skin-and-data.md)。按变更选择离线截图、实机交互或两者。

## 1. 离线构建

在项目根目录运行 `cargo build --offline`，确认退出码和编译器输出。涉及已有测试覆盖的逻辑时运行 `cargo test --offline`。

若默认目录的可执行文件正在使用，可指定独立的 `--target-dir`。实机测试应启动本次构建产生的可执行文件。

## 2. 离线截图

`--dump-screenshot` 输出 PNG 后退出。截图、日志和临时脚本写入会话 scratch 或系统临时目录。

```powershell
$kstartShot = Join-Path $env:TEMP 'kstart-main.png'
cargo run --offline -- --dump-screenshot $kstartShot
```

可在应用参数中加以下开关。核对实际生成的文件、尺寸和画面。

| 场景 | 额外参数 |
| --- | --- |
| 第 2 类别 | `--cat2` |
| 主菜单、列表右键菜单、快捷方式右键菜单、皮肤菜单预览 | `--open-menu`、`--open-ctx-menu`、`--open-item-menu`、`--open-skin-menu` |
| 框选或多选高亮 | `--demo-marquee`、`--demo-selected` |
| 关于、编辑快捷方式、备注、类别管理的绘制预览 | `--modal-about`、`--modal-edit`、`--modal-edit-remark`、`--modal-cat` |

离线菜单截图会合成在主窗体上。需要确认独立窗口、屏幕边缘定位或原生控件时，使用实机验证。编辑预览需要测试数据中存在相应的快捷方式。

## 3. 实机验证

1. 在会话 scratch 准备测试工作目录，放入所需的 `skin/`、`assets/` 和隔离的 `user/` 数据。以该目录作为 `Start-Process -WorkingDirectory`。使用真实数据样本时复制到测试目录。
2. 使用 `Start-Process -WindowStyle Hidden -PassThru` 启动并重定向输出与错误日志。按测试进程 PID 枚举窗口，等待目标窗口出现并确认进程仍在运行。主窗体为 `KStartKStart5WindowClass`，菜单为 `KStartPopupMenuClass`，对话框类名见 [UI 规则](../../rules/02-ui-skin-and-data.md#3-弹出菜单与对话框)。
3. 并列核对任务相关结果：
   - **窗体缩放与裁剪**：使用 `SetWindowPos` 测试缩小和放大，比较 `GetWindowRect`、`GetClientRect` 和 `GetWindowRgnBox` 的宽高。用 `PrintWindow` 检查边框和透明角。
   - **菜单**：通过对应按钮或右键操作打开菜单，以菜单自身的句柄检查窗口位置、皮肤绘制和点击命中。检查靠近屏幕边缘时的定位、适用的滚动及关闭行为。
   - **搜索**：检查输入时主列表保持原样、回车出现结果、首项选中、方向键切换和回车执行。用隔离数据中的测试快捷方式验证执行。
   - **数据提交**：检查确认、取消和运行期持久化，仅比较测试目录中的前后数据。
4. 用 `try/finally` 清理本次启动的测试进程，通过保存的 PID 或进程对象确认退出。保留用户原有的 KStart 进程。

### 主界面工具栏入口回归

控件提示回归：设置 `KSTART_CONTROL_TOOLTIP_UI_BASE` 为含公共资源的隔离目录，运行 `cargo test --offline --bin kstart main_controls_hover_tips_when_requested -- --nocapture --test-threads=1`。检查五个工具栏按钮、三个标题按钮、原生搜索输入框及右侧搜索选项按钮的提示文字、普通字体、移出隐藏，以及输入焦点、文字和选区保持；输出 `control-tip-*.png`。搜索框通过原生 EDIT 的鼠标消息验证，其余通过主窗口消息验证。

顶部最近使用名称、插件中心及邮件检测提示也由上述回归覆盖，包含最近使用名称更新和置空。F1 默认处理回归复用 `KSTART_SEARCH_EDIT_UI_BASE` 下的 `native_main_search_keyboard_and_layout_when_requested`，检查主窗口、原生输入框和待同步焦点状态收到 F1 时焦点及选区保持；这是窗口消息回归，不等同于 PixPin 物理按键验收。

设置 `KSTART_TOOLBAR_UI_BASE` 为包含公共资源的隔离目录，运行 `cargo test --offline --bin kstart live_messenger_toolbar_actions_when_requested -- --nocapture --test-threads=1`。使用 LiveMessenger(搜索版) 的实际配置与贴图，按从左到右顺序重放五个按钮的按下、松开消息，检查主菜单、类别管理、栏目排序、添加新栏目、热键管理，以及取消后栏目数据和主窗口仍保留。热键管理打开期间继续点击主菜单，再点击原入口验证窗口复用；截图输出到 `toolbar-shots/`。此检查使用消息模拟，不代表物理鼠标实测。

### 分类与栏目悬停提示回归

分类与栏目悬停提示回归：设置 `KSTART_NAV_TOOLTIP_UI_BASE` 为含公共资源的隔离目录，运行 `cargo test --offline --bin kstart category_and_column_hover_tips_when_requested -- --nocapture --test-threads=1`。用真实主窗口消息和坐标重放检查分类名称、栏目数量、空栏目、实时数量变化、跨分类切换、移出隐藏、长名称折行、屏幕边界及提示不抢焦点，并导出目录内的 `*-tooltip.png`。快捷方式提示设置单独检查，不改变导航提示的默认可见性。

### 类别管理与名称编辑回归

类别管理贴边隐藏与名称编辑回归：设置 `KSTART_CATEGORY_UI_BASE` 为包含 `skin/`、`assets/`、`icons/` 和隔离 `user/` 的测试目录，运行 `cargo test --offline --bin kstart category_manager_docking_and_rename_when_requested -- --nocapture --test-threads=1`。测试在真实窗口中重放三轮贴边移入、移出，检查类别与栏目改名的确定、取消、关闭及持久化，检查类别父窗口恢复、重复入口和关于窗口共存，并导出 `category-shots/` 画面。坐标重放不等同于物理鼠标验收。

### 高级设置关闭与焦点回归

首次启动默认选项回归：设置 `KSTART_DEFAULT_OPTIONS_UI_BASE` 为含公共资源但没有 `user/config.ini` 的隔离目录，运行 `cargo test --offline --bin kstart first_run_advanced_defaults_and_existing_choices_when_requested -- --nocapture --test-threads=1`。检查三项默认勾选、默认关闭按钮隐藏到托盘，以及已有显式关闭设置的重载与画面；输出 `default-options-true.png` 和 `default-options-false.png`。开机启动项写入和删除由 `autorun_creates_quoted_command_and_can_be_disabled_in_isolated_key` 使用独立注册表测试键验证，不修改实际开机启动项；不代表已执行注销或重启验收。

设置 `KSTART_ADVANCED_CLOSE_UI_BASE` 为包含公共资源和隔离 `user/` 的测试目录，运行 `cargo test --offline --bin kstart closing_advanced_does_not_activate_main_when_requested -- --nocapture --test-threads=1`。测试启用悬停激活，检查主窗口展开、贴边收起、隐藏、最小化及预先禁用时，高级设置取消和关闭均不激活主窗口、不保存设置草稿；检查后续鼠标采样、关于窗口共存及子编辑器返回原父窗口，导出 `advanced-close-shots/` 截图。交互使用消息模拟和坐标重放。

### 全部弹窗关闭与父窗口回归

设置 `KSTART_DIALOG_CLOSE_UI_BASE` 为含 `skin/`、`assets/`、`icons/` 的隔离目录，运行 `cargo test --offline --bin kstart all_dialogs_close_without_activating_main_when_requested -- --nocapture --test-threads=1`。实际创建系统功能、超链接、热键、计划任务、栏目、字体、间距、特定视图、系统文件/目录选择、关于、高级设置、皮肤、类别、栏目排序、最近使用、快捷方式、搜索、升级和提醒窗口，检查取消和关闭时主窗口展开、隐藏、最小化、预先禁用、贴边裁剪状态及前台焦点保持，检查随后悬停采样不抢焦点。另检查系统功能、超链接和名称子编辑器返回原父窗口、保留未提交草稿，以及关于窗口共存；名称编辑覆盖确认。截图输出到 `dialog-close-shots/`。交互为窗口消息与坐标重放，不代表物理鼠标实测。

### 搜索窗口与主窗口共存回归

设置 `KSTART_SEARCH_HOTKEY_UI_BASE` 为包含 `skin/`、`assets/`、`user/` 的隔离目录，运行：

```powershell
cargo test --offline search_hotkey_preserves_main_visibility_when_requested -- --nocapture --test-threads=1
```

此回归会实际创建窗口并运行消息循环：检查隐藏、最小化及正常主窗口下打开搜索；重复快捷键复用搜索，保留关键词、结果、选中项和最大化状态；切换关于窗口再唤回搜索；关闭搜索不误触发悬停激活；重放三轮鼠标坐标，检查贴边区域收起和展开并导出 `search-shots/` 画面；通过结果启动一个会自动关闭的隔离测试软件，检查前台焦点。贴边使用坐标重放，不能据此宣称已验证物理鼠标持续操作或快捷键真实按键体验。

### 单程序升级文件替换回归

运行 `cargo test --offline --lib -- --test-threads=1`，检查同路径另一实例的检测、忽略发起升级实例及退出后解除占用；检查短暂文件锁释放后继续安装、持续占用时停止但不回滚、重启失败不回滚、旧升级器移除与用户数据保持。升级前和准备完成时均检查其他实例，发起实例退出后再次检查，发现占用须报告 PID；原子替换仅对 Windows 错误 5、32、33 限时重试，失败应报告目标文件路径。

运行 `cargo test --offline --test updater_process -- --test-threads=1`，验证同一主程序的临时副本通过 `--update-job` 进入升级模式，错误任务不会初始化主界面或生成用户配置。打包后启用 `KSTART_PACKAGE_FIXTURE` 执行真实发行包回归，确认只有主程序且不含旧升级器及 `user/`。

### 同路径单实例与唤回回归

离线构建后，在可交互的 Windows 桌面运行 `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/test-single-instance.ps1`。脚本启动隔离的程序副本，按可执行文件的完整路径与 PID 检查并发启动、重复启动和重新启动后的进程数，验证路径大小写变体、不同路径独立唤回、后台、托盘隐藏、最小化、贴边收起、前台和键盘焦点、搜索窗口及草稿保留，以及离线截图。脚本退出时恢复原 KStart 开机启动项，清理本次启动的测试进程。在输出目录查看 `reactivated.png`。

### 主菜单检查升级与默认提示条回归

设置 `KSTART_MENU_UPDATE_UI_BASE` 为含公共资源且没有 `user/config.ini` 的隔离目录，运行 `cargo test --offline --bin kstart main_menu_update_and_tooltip_defaults_when_requested -- --nocapture --test-threads=1`。检查缺省简单提示条、已有标准及不显示选择重载保持、总在最上位于钉在桌面之前、开启与关闭即时生效且可重新读取、独立弹窗不随主窗口置顶、检查升级位于关于之前、菜单消息点击打开并复用普通非置顶的升级弹窗、关于窗口共存和关闭；查看 `menu-update.png` 与 `menu-update-dialog.png`。此回归使用真实窗口消息，不代表物理鼠标实测。

### 横排间距预览与列表透明度回归

设置 `KSTART_SPACING_OPACITY_UI_BASE` 为含公共资源的隔离目录，运行 `cargo test --offline --bin kstart spacing_preview_and_opacity_slider_when_requested -- --nocapture --test-threads=1`。通过高级设置打开间距预览，检查五种样式的图标、独立间距和确认回填，覆盖未提交的大图标复选框切换、内层样式回写、宽度联动及取消和关闭恢复；检查透明度滑块的键盘步进、上下限、连续拖动和反向拖动，以及标签和草稿同步。截图在 `spacing-opacity-shots/`，交互通过窗口消息模拟。

### 关于窗口介绍区回归

设置 `KSTART_NATIVE_UI_BASE` 为含资源和隔离数据的目录，并设置 `KSTART_ABOUT_UI_ONLY=1`，运行 `cargo test --offline --bin kstart native_controls_and_editing_when_requested -- --nocapture --test-threads=1`。检查联系分组框、只读 EDIT、系统滚动条宽度、连续滚轮、上下行与翻页及边界、缩放和关闭，查看 `native-shots/about.png` 及 `about-frame.png`。此项使用窗口消息模拟，不代表物理鼠标拖动验收。

### 升级说明滚动条回归

设置 `KSTART_UPDATE_UI=1`、`KSTART_UPDATE_SHOT` 为临时 PNG 路径，运行 `cargo test --offline --bin kstart native_update_dialog_when_requested -- --nocapture --test-threads=1`。检查 6000 行中文说明完整性、只读和选择、系统滚动条宽度、连续滚轮、行及翻页和上下边界、长短内容切换、放大缩小、下载状态隐藏滚动条及发布页按钮可用；查看指定截图及同目录 `update-progress.png`。测试运行真实消息循环并检查空闲绘制收敛，使用窗口消息模拟，不代表物理鼠标拖动验收。

### 快捷方式空白处双击回归

设置 `KSTART_BLANK_ADD_UI_BASE` 为包含皮肤和资源的隔离目录，运行 `cargo test --offline --bin kstart blank_double_click_custom_add_when_requested -- --nocapture --test-threads=1`。重放单击、双击、松手，检查当前分类及非首栏目、自定义添加草稿、取消、关闭和确定后的持久化，查看目录下 `blank-double-click.png`。测试使用窗口消息模拟，不代表物理鼠标双击实测。

快捷方式空白回归同时覆盖 PixPin 短名称右侧原整格命中位置：检查 ListBlank、箭头、无提示及双击新建，查看 pixpin-right-blank.png。运行 short_name_does_not_make_cell_padding_clickable 覆盖五种布局及两档字体，运行 shortcut_feedback_matches_hover_and_insertion_cells 检查拖放仍使用整格。

默认皮肤回归：运行 default_search_skin_exists_loads_and_preserves_saved_choice，检查发行资源中 LiveMessenger(搜索版) 的发现、配置与贴图加载，缺省/空值/无效配置的默认选择、已存选择优先、默认皮肤缺失及皮肤列表为空时的回退。首次启动截图使用没有 user 配置的隔离目录。
