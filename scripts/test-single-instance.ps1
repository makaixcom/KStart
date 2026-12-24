param(
    [string]$Executable = (Join-Path $PSScriptRoot '../target/debug/kstart.exe')
)

$ErrorActionPreference = 'Stop'
$Executable = (Resolve-Path -LiteralPath $Executable).Path
$repo = Split-Path -Parent $PSScriptRoot
$fixture = Join-Path $env:TEMP ('kstart-single-instance-' + [Guid]::NewGuid())
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class KStartInstanceTest {
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string name, string title);
    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr window, out int pid);
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")]
    private static extern IntPtr WindowFromPoint(Point position);
    [DllImport("user32.dll")]
    private static extern void mouse_event(uint flags, uint dx, uint dy, uint data, IntPtr extra);
    [DllImport("user32.dll")]
    private static extern bool GetGUIThreadInfo(uint thread, ref GuiThreadInfo info);
    [DllImport("user32.dll")]
    private static extern bool IsChild(IntPtr parent, IntPtr child);
    [DllImport("user32.dll")]
    public static extern bool ShowWindow(IntPtr window, int command);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")]
    public static extern bool IsIconic(IntPtr window);
    [DllImport("user32.dll")]
    public static extern bool PostMessage(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("user32.dll")]
    public static extern IntPtr GetDlgItem(IntPtr window, int id);
    [DllImport("user32.dll", EntryPoint = "SendMessageW", CharSet = CharSet.Unicode)]
    private static extern IntPtr SetText(IntPtr window, uint message, IntPtr size, string text);
    [DllImport("user32.dll", EntryPoint = "SendMessageW", CharSet = CharSet.Unicode)]
    private static extern IntPtr GetText(IntPtr window, uint message, IntPtr size, StringBuilder text);
    [DllImport("user32.dll")]
    public static extern int GetWindowRgnBox(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr window, IntPtr dc, uint flags);
    [StructLayout(LayoutKind.Sequential)]
    public struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    private struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)]
    private struct GuiThreadInfo {
        public int Size, Flags;
        public IntPtr Active, Focus, Capture, MenuOwner, MoveSize, Caret;
        public Rect CaretRect;
    }

    public static bool HasKeyboardFocus(IntPtr window) {
        var info = new GuiThreadInfo { Size = Marshal.SizeOf(typeof(GuiThreadInfo)) };
        return GetGUIThreadInfo(0, ref info) && info.Active == window &&
            (info.Focus == window || IsChild(window, info.Focus));
    }

    public static void ClickLauncher(IntPtr window, int x, int y) {
        if (WindowFromPoint(new Point { X = x, Y = y }) == window) {
            mouse_event(0x0002, 0, 0, 0, IntPtr.Zero);
            mouse_event(0x0004, 0, 0, 0, IntPtr.Zero);
        }
    }

    public static void SetDraft(IntPtr window, string text) {
        SetText(window, 0x000C, IntPtr.Zero, text);
    }

    public static string ReadDraft(IntPtr window) {
        var text = new StringBuilder(256);
        GetText(window, 0x000D, new IntPtr(text.Capacity), text);
        return text.ToString();
    }

    public static IntPtr FindProcessWindow(int pid, string name = "KStartKStart5WindowClass") {
        var window = IntPtr.Zero;
        while ((window = FindWindowEx(IntPtr.Zero, window, name, null)) != IntPtr.Zero) {
            int owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == pid) return window;
        }
        return IntPtr.Zero;
    }
}
'@

function Wait-For([scriptblock]$Condition, [string]$Failure) {
    $timeout = [Diagnostics.Stopwatch]::StartNew()
    while ($timeout.Elapsed.TotalSeconds -lt 8) {
        $result = & $Condition
        if ($result -and ($result -isnot [IntPtr] -or $result -ne [IntPtr]::Zero)) { return $result }
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 25
    }
    throw $Failure
}

function Launch([string]$Path, [string]$Arguments) {
    $options = @{ FilePath = $Path; WorkingDirectory = (Split-Path -Parent $Path); WindowStyle = 'Hidden'; PassThru = $true }
    if ($Arguments) { $options.ArgumentList = $Arguments }
    $process = Start-Process @options
    $children.Add($process)
    return $process
}

function Focus-Launcher {
    $null = [KStartInstanceTest]::SetForegroundWindow($launcher.Handle)
    if ([KStartInstanceTest]::GetForegroundWindow() -ne $launcher.Handle) {
        $point = $launcher.PointToScreen([Drawing.Point]::new(20, 20))
        $savedCursor = [Windows.Forms.Cursor]::Position
        try {
            [Windows.Forms.Cursor]::Position = $point
            [KStartInstanceTest]::ClickLauncher($launcher.Handle, $point.X, $point.Y)
            [Windows.Forms.Application]::DoEvents()
        } finally { [Windows.Forms.Cursor]::Position = $savedCursor }
    }
    $null = Wait-For { [KStartInstanceTest]::GetForegroundWindow() -eq $launcher.Handle } '测试启动器无法获取前台焦点'
}

function Assert-ProcessForPath([string]$Path, [int]$ExpectedId) {
    $instances = @(Get-Process -Name kstart -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Path })
    if ($instances.Count -ne 1 -or $instances[0].Id -ne $ExpectedId) {
        throw "路径 $Path 应只保留 PID $ExpectedId，实际 PID 为 $($instances.Id -join ', ')"
    }
}

function Assert-Reactivation([IntPtr]$Window, [string]$Scenario, [string]$Path = $firstPath) {
    Focus-Launcher
    $duplicate = Launch $Path
    if (!$duplicate.WaitForExit(8000) -or $duplicate.ExitCode -ne 0) {
        throw "${Scenario}：重复启动未正常退出"
    }
    $null = Wait-For {
        [KStartInstanceTest]::GetForegroundWindow() -eq $Window -and
        [KStartInstanceTest]::HasKeyboardFocus($Window) -and
        [KStartInstanceTest]::IsWindowVisible($Window) -and ![KStartInstanceTest]::IsIconic($Window)
    } "${Scenario}：原主窗口未显示或未取得前台焦点"
    Assert-ProcessForPath $firstPath $first.Id
    Assert-ProcessForPath $secondPath $second.Id
    Write-Output "$Scenario OK"
}

function Region-Width([IntPtr]$Window) {
    $region = New-Object KStartInstanceTest+Rect
    $null = [KStartInstanceTest]::GetWindowRgnBox($Window, [ref]$region)
    return ($region.Right - $region.Left)
}

function Save-Window([IntPtr]$Window, [string]$Path) {
    $rect = New-Object KStartInstanceTest+Rect
    $null = [KStartInstanceTest]::GetWindowRect($Window, [ref]$rect)
    $bitmap = [Drawing.Bitmap]::new(($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top))
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $dc = $graphics.GetHdc()
        try {
            if (![KStartInstanceTest]::PrintWindow($Window, $dc, 2)) { throw '主窗口截图失败' }
        } finally { $graphics.ReleaseHdc($dc) }
        $bitmap.Save($Path, [Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

$run = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Software\Microsoft\Windows\CurrentVersion\Run', $true)
$oldRun = $run.GetValue('KStart', $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
if ($null -ne $oldRun) { $oldKind = $run.GetValueKind('KStart') }
$children = [Collections.Generic.List[Diagnostics.Process]]::new()
$launcher = [Windows.Forms.Form]::new()
try {
    $launcher.Text = 'KStart 单实例回归测试'
    $launcher.TopMost = $true
    $launcher.StartPosition = 'Manual'
    $screen = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $launcher.Bounds = [Drawing.Rectangle]::new(($screen.Right - 320), ($screen.Top + 50), 300, 110)
    $launcher.Show()
    Focus-Launcher
    foreach ($name in 'first', 'second') {
        $copy = Join-Path $fixture $name
        $null = New-Item -ItemType Directory -Path "$copy/user" -Force
        Copy-Item -LiteralPath $Executable -Destination "$copy/kstart.exe"
        foreach ($resource in 'skin', 'assets', 'icons') {
            Copy-Item -LiteralPath (Join-Path $repo $resource) -Destination $copy -Recurse
        }
        Set-Content -LiteralPath "$copy/user/config.ini" -Encoding ASCII -Value @(
            '[Config]', 'EnableHotkey=0', 'AlwaysOnTop=0', 'WindowLeft=0', 'WindowTop=150',
            '[Advanced]', 'auto_start=0', 'auto_hide=1', 'hide_delay=100', 'center_pointer=0', 'tray_visibility=0', 'close_minimizes=1'
        )
    }

    $firstPath = Join-Path $fixture 'first/kstart.exe'
    $secondPath = Join-Path $fixture 'second/kstart.exe'
    $pair = @((Launch $firstPath), (Launch $firstPath))
    $null = Wait-For { $pair[0].HasExited -or $pair[1].HasExited } '并发启动产生了两个实例'
    $exited = @($pair | Where-Object HasExited)
    if ($exited.Count -ne 1 -or $exited[0].ExitCode -ne 0) { throw '并发启动未保留一个正常实例' }
    $first = $pair | Where-Object { !$_.HasExited }
    $main = Wait-For { [KStartInstanceTest]::FindProcessWindow($first.Id) } '主窗口未创建'
    $second = Launch $secondPath
    $other = Wait-For { [KStartInstanceTest]::FindProcessWindow($second.Id) } '不同路径的副本未创建主窗口'
    Assert-ProcessForPath $firstPath $first.Id
    Assert-ProcessForPath $secondPath $second.Id
    Write-Output "并发启动后每个路径各有一个进程，PID 为 $($first.Id) 和 $($second.Id)"

    Assert-Reactivation $main '后台唤回'
    Assert-Reactivation $main '路径大小写变体唤回' $firstPath.ToUpperInvariant()
    Assert-Reactivation $other '另一副本独立唤回' $secondPath
    $null = [KStartInstanceTest]::PostMessage($main, 0x0010, 0, 0)
    $null = Wait-For { ![KStartInstanceTest]::IsWindowVisible($main) } '关闭按钮路径未隐藏主窗口'
    Assert-Reactivation $main '托盘隐藏唤回'
    $null = [KStartInstanceTest]::ShowWindow($main, 6)
    Assert-Reactivation $main '最小化唤回'

    $null = [KStartInstanceTest]::PostMessage($main, (0x8000 + 35), 0, 0)
    $search = Wait-For { [KStartInstanceTest]::FindProcessWindow($first.Id, 'KStartModalDialogClass') } '搜索窗口未创建'
    $query = Wait-For { [KStartInstanceTest]::GetDlgItem($search, 1500) } '搜索输入框未创建'
    [KStartInstanceTest]::SetDraft($query, 'notepad draft')
    Assert-Reactivation $main '搜索窗口共存时唤回'
    if (![KStartInstanceTest]::IsWindowVisible($search) -or [KStartInstanceTest]::ReadDraft($query) -ne 'notepad draft') {
        throw '重复启动改变了原搜索窗口或搜索草稿'
    }
    $null = [KStartInstanceTest]::PostMessage($search, 0x0010, 0, 0)
    $null = Wait-For { [KStartInstanceTest]::FindProcessWindow($first.Id, 'KStartModalDialogClass') -eq [IntPtr]::Zero } '搜索窗口未关闭'
    $null = Wait-For { (Region-Width $main) -gt 3 } '主窗口未展开'
    $expandedWidth = Region-Width $main
    $oldCursor = [Windows.Forms.Cursor]::Position
    try {
        $bounds = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
        $rect = New-Object KStartInstanceTest+Rect
        $null = [KStartInstanceTest]::GetWindowRect($main, [ref]$rect)
        Focus-Launcher
        [Windows.Forms.Cursor]::Position = [Drawing.Point]::new(($rect.Left + 20), ($rect.Top + 20))
        Start-Sleep -Milliseconds 250
        [Windows.Forms.Cursor]::Position = [Drawing.Point]::new(($bounds.Right - 20), ($bounds.Bottom - 20))
        $null = Wait-For { (Region-Width $main) -gt 0 -and (Region-Width $main) -lt $expandedWidth } '主窗口未贴边收起'
        Assert-Reactivation $main '贴边唤回'
        if ((Region-Width $main) -ne $expandedWidth) { throw '唤回后主窗口仍被贴边裁剪' }
        Save-Window $main (Join-Path $fixture 'reactivated.png')
    } finally { [Windows.Forms.Cursor]::Position = $oldCursor }

    $snapshot = Join-Path $fixture 'offline.png'
    $dump = Launch $firstPath ('--dump-screenshot "{0}"' -f $snapshot)
    if (!$dump.WaitForExit(8000) -or $dump.ExitCode -ne 0 -or !(Test-Path -LiteralPath $snapshot)) {
        throw '运行中的同路径实例阻止了离线截图'
    }
    if ($first.HasExited -or $second.HasExited -or [KStartInstanceTest]::FindProcessWindow($second.Id) -ne $other) {
        throw '测试期间已有实例或不同路径的窗口意外退出'
    }
    Stop-Process -InputObject $first
    $first.WaitForExit()
    $restarted = Launch $firstPath
    $null = Wait-For { [KStartInstanceTest]::FindProcessWindow($restarted.Id) } '原进程退出后，同路径无法重启'
    Assert-ProcessForPath $firstPath $restarted.Id
    Assert-ProcessForPath $secondPath $second.Id
    Write-Output "离线截图及退出后重启 OK，截图目录 $fixture"
} finally {
    foreach ($child in $children) {
        if (!$child.HasExited) { Stop-Process -InputObject $child; $child.WaitForExit() }
        $child.Dispose()
    }
    $launcher.Dispose()
    if ($null -ne $oldRun) { $run.SetValue('KStart', $oldRun, $oldKind) }
    $run.Dispose()
}
