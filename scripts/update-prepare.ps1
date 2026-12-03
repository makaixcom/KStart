param([string]$ZipUrl, [string]$ExpectedHash, [string]$Stage, [string]$Target, [string]$ExeName)
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$ProgressPreference = 'SilentlyContinue'
$zip = Join-Path $Stage 'update.zip'
Invoke-WebRequest -UseBasicParsing -Uri $ZipUrl -OutFile $zip -TimeoutSec 300
if ($ExpectedHash -notmatch '^[a-fA-F0-9]{64}$' -or (Get-FileHash -LiteralPath $zip -Algorithm SHA256).Hash -ne $ExpectedHash) { throw '更新包 SHA256 校验失败' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::OpenRead($zip)
try {
    $roots = @()
    foreach ($entry in $archive.Entries) {
        $parts = $entry.FullName.Replace('\','/').Split('/')
        if ($parts.Count -lt 2 -or $parts[0] -notlike 'KStart-*-windows-x64' -or $entry.FullName -match '(^|[\\/])\.\.([\\/]|$)|:|^[\\/]') { throw '更新包包含无效路径' }
        $roots += $parts[0]
        # 只允许替换发行程序及公共资源；拒绝用户数据和任意其他文件。
        if ($parts[1] -and $parts[1] -notin @('kstart.exe','skin','assets','icons','README.md','LICENSE','LICENSE.md','LICENSE.txt')) { throw '更新包包含非发行文件' }
    }
    $roots = @($roots | Select-Object -Unique)
    if ($roots.Count -ne 1) { throw '更新包目录结构错误' }
} finally { $archive.Dispose() }
$unpack = Join-Path $Stage 'unpack'
Expand-Archive -LiteralPath $zip -DestinationPath $unpack
$source = Join-Path $unpack $roots[0]
if (!(Test-Path -LiteralPath (Join-Path $source 'kstart.exe') -PathType Leaf)) { throw '更新包缺少 kstart.exe' }
# 提前验证安装目录可写，避免退出程序后才发现权限问题。
$probe = Join-Path $Target ('.kstart-write-test-' + [guid]::NewGuid().ToString('N'))
[IO.File]::WriteAllText($probe, '')
Remove-Item -LiteralPath $probe
@{ target=$Target; source=$source; exeName=$ExeName } | ConvertTo-Json | Set-Content -LiteralPath (Join-Path $Stage 'plan.json') -Encoding UTF8
