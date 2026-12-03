# 离线验证真实解压和替换脚本；仅替换网络请求与启动进程。
$ErrorActionPreference = 'Stop'
$testRoot = Join-Path $env:TEMP ('kstart-updater-test-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $testRoot | Out-Null
$package = Join-Path $testRoot 'KStart-9.0.0-windows-x64'
$target = Join-Path $testRoot 'installed'
$stage = Join-Path $testRoot 'stage'
foreach ($dir in @($package,$target,$stage,(Join-Path $target 'user'))) { New-Item -ItemType Directory -Path $dir -Force | Out-Null }
Set-Content -LiteralPath (Join-Path $package 'kstart.exe') -Value 'new-binary'
Set-Content -LiteralPath (Join-Path $target 'kstart.exe') -Value 'old-binary'
Set-Content -LiteralPath (Join-Path $target 'user/config.ini') -Value 'keep-user-data'
$fixtureZip = Join-Path $testRoot 'fixture.zip'
Compress-Archive -LiteralPath $package -DestinationPath $fixtureZip
$fixtureHash = (Get-FileHash -LiteralPath $fixtureZip -Algorithm SHA256).Hash
function Invoke-WebRequest {
    param($Uri,$OutFile,[switch]$UseBasicParsing,$TimeoutSec)
    if ($OutFile) { Copy-Item -LiteralPath $fixtureZip -Destination $OutFile }
    else { @{ Content=$fixtureHash } }
}
function Start-Process {
    param($FilePath,$WorkingDirectory)
    if ($fixtureRestartFailure) { throw '测试重启失败' }
    if (!(Test-Path -LiteralPath $FilePath)) { throw '重启路径无效' }
    Set-Content -LiteralPath (Join-Path $WorkingDirectory 'restarted') -Value 'yes'
}
& (Join-Path $PSScriptRoot 'update-prepare.ps1') -ZipUrl 'fixture' -ExpectedHash $fixtureHash -Stage $stage -Target $target -ExeName 'kstart.exe'
& (Join-Path $PSScriptRoot 'update-apply.ps1') -Stage $stage -ProcessId 2147483647
if ((Get-Content -LiteralPath (Join-Path $target 'kstart.exe') -Raw).Trim() -ne 'new-binary') { throw '程序未替换' }
if ((Get-Content -LiteralPath (Join-Path $stage 'backup/kstart.exe') -Raw).Trim() -ne 'old-binary') { throw '备份错误' }
if ((Get-Content -LiteralPath (Join-Path $target 'user/config.ini') -Raw).Trim() -ne 'keep-user-data') { throw '用户数据被改变' }
if (!(Test-Path -LiteralPath (Join-Path $target 'restarted'))) { throw '未重启' }
$fixtureHash = '0' * 64
$rejected = $false
try { & (Join-Path $PSScriptRoot 'update-prepare.ps1') -ZipUrl 'fixture' -ExpectedHash $fixtureHash -Stage $stage -Target $target -ExeName 'kstart.exe' }
catch { $rejected = $true }
if (!$rejected) { throw '损坏的更新包未被拒绝' }
$rollbackStage = Join-Path $testRoot 'rollback-stage'
New-Item -ItemType Directory -Path $rollbackStage | Out-Null
$plan = Get-Content -LiteralPath (Join-Path $stage 'plan.json') -Raw | ConvertFrom-Json
Set-Content -LiteralPath (Join-Path $plan.source 'kstart.exe') -Value 'next-binary'
$plan | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $rollbackStage 'plan.json') -Encoding UTF8
$fixtureRestartFailure = $true
& (Join-Path $PSScriptRoot 'update-apply.ps1') -Stage $rollbackStage -ProcessId 2147483647 -Silent
if ((Get-Content -LiteralPath (Join-Path $target 'kstart.exe') -Raw).Trim() -ne 'new-binary') { throw '安静升级失败时未恢复旧文件' }
if (!(Test-Path -LiteralPath (Join-Path $rollbackStage 'error.txt'))) { throw '安静升级失败时应记录错误' }
if ((Get-Content -LiteralPath (Join-Path $target 'user/config.ini') -Raw).Trim() -ne 'keep-user-data') { throw '安静升级失败时用户数据被改变' }
Write-Output '安静升级失败的恢复和错误记录验证通过。'
Write-Output "更新替换、旧文件备份、用户数据保留、重启和校验失败验证通过。测试目录：$testRoot"
