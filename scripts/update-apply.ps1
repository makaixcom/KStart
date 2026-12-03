param([string]$Stage, [int]$ProcessId, [switch]$Silent)
$ErrorActionPreference = 'Stop'
$plan = Get-Content -LiteralPath (Join-Path $Stage 'plan.json') -Raw | ConvertFrom-Json
$target = [IO.Path]::GetFullPath($plan.target).TrimEnd('\')
$backup = Join-Path $Stage 'backup'
$changed = [Collections.Generic.List[object]]::new()
try {
    $process = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    if ($process -and !$process.WaitForExit(60000)) { throw '等待 KStart 退出超时，未替换程序' }
    New-Item -ItemType Directory -Path $backup | Out-Null
    foreach ($file in Get-ChildItem -LiteralPath $plan.source -File -Recurse) {
        $relative = $file.FullName.Substring($plan.source.Length).TrimStart('\')
        if ($relative -eq 'kstart.exe') { $relative = $plan.exeName }
        $destination = [IO.Path]::GetFullPath((Join-Path $target $relative))
        if (!$destination.StartsWith($target + '\', [StringComparison]::OrdinalIgnoreCase)) { throw '目标路径越界' }
        $saved = Join-Path $backup $relative
        $existed = Test-Path -LiteralPath $destination -PathType Leaf
        if ($existed) {
            New-Item -ItemType Directory -Path (Split-Path -Parent $saved) -Force | Out-Null
            Copy-Item -LiteralPath $destination -Destination $saved
        }
        $changed.Add(@{ destination=$destination; saved=$saved; existed=$existed })
        New-Item -ItemType Directory -Path (Split-Path -Parent $destination) -Force | Out-Null
        Copy-Item -LiteralPath $file.FullName -Destination $destination -Force
    }
    Start-Process -FilePath (Join-Path $target $plan.exeName) -WorkingDirectory $target
} catch {
    $failure = $_.Exception.Message
    $rollbackErrors = @()
    for ($i=$changed.Count-1; $i -ge 0; $i--) {
        $item=$changed[$i]
        try {
            if ($item.existed) { Copy-Item -LiteralPath $item.saved -Destination $item.destination -Force }
            elseif (Test-Path -LiteralPath $item.destination) { Remove-Item -LiteralPath $item.destination }
        } catch { $rollbackErrors += $_.Exception.Message }
    }
    $message = "升级失败：$failure`r`n旧文件已恢复。"
    if ($rollbackErrors.Count) { $message = "升级失败：$failure`r`n部分文件恢复失败，请从以下备份目录恢复：$backup`r`n$($rollbackErrors -join '; ')" }
    $message | Set-Content -LiteralPath (Join-Path $Stage 'error.txt') -Encoding UTF8
    if (!$Silent) {
        Add-Type -AssemblyName System.Windows.Forms
        [Windows.Forms.MessageBox]::Show($message, 'KStart 升级失败') | Out-Null
    }
}
# 保留本次备份和错误日志，供恢复与诊断使用；不递归删除计算所得路径。
