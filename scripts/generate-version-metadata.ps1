param(
    [Parameter(Mandatory)][string]$NotesPath,
    [string]$ArchiveDirectory = (Join-Path (Split-Path -Parent $PSScriptRoot) 'dist'),
    [string]$ManifestPath = (Join-Path (Split-Path -Parent $PSScriptRoot) 'Cargo.toml'),
    [ValidatePattern('^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$')][string]$Repository = 'makaixcom/KStart'
)
$ErrorActionPreference = 'Stop'
$manifest = Get-Content -LiteralPath $ManifestPath -Raw
$package = [regex]::Match($manifest, '(?ms)^\[package\]\s*\r?\n(.*?)(?=^\[|\z)').Groups[1].Value
$version = [regex]::Match($package, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if ($version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9.-]+)?$') { throw 'Cargo.toml 的版本号无效，不能带 v 前缀' }
$name = "KStart-$version-windows-x64.zip"
$archive = Join-Path $ArchiveDirectory $name
$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
$checksum = [IO.File]::ReadAllText("$archive.sha256").Trim()
$match = [regex]::Match($checksum, '^([a-fA-F0-9]{64})\s+(.+)$')
if (!$match.Success -or $match.Groups[1].Value -ine $hash -or $match.Groups[2].Value -cne $name) { throw 'ZIP 与 SHA256 文件不一致，拒绝生成版本文件' }
$notes = [IO.File]::ReadAllText($NotesPath, [Text.UTF8Encoding]::new($false, $true))
if ([string]::IsNullOrWhiteSpace($notes)) { throw '升级描述不能为空' }
$base = "https://github.com/$Repository/releases"
$metadata = [ordered]@{
    version = $version
    notes = $notes
    download_url = "$base/download/$version/$name"
    sha256 = $hash
    release_url = "$base/tag/$version"
}
$output = Join-Path $ArchiveDirectory 'version.json'
[IO.File]::WriteAllText($output, ($metadata | ConvertTo-Json -Depth 4), [Text.UTF8Encoding]::new($false))
Write-Output "已生成版本文件：$output"
