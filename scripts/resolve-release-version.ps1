param(
    [string]$RepositoryPath = (Split-Path -Parent $PSScriptRoot),
    [ValidateSet('push', 'workflow_dispatch')][string]$EventName = 'push',
    [ValidateSet('branch', 'tag')][string]$RefType = 'branch',
    [string]$RefName,
    [string]$Before
)
$ErrorActionPreference = 'Stop'
$RepositoryPath = [IO.Path]::GetFullPath($RepositoryPath).Replace('\', '/')
function Read-PackageVersion([string]$Manifest) {
    $package = [regex]::Match($Manifest, '(?ms)^\[package\]\s*\r?\n(.*?)(?=^\[|\z)').Groups[1].Value
    $value = [regex]::Match($package, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
    if ($value -notmatch '^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z]+(?:[.-][0-9A-Za-z]+)*)?$') {
        throw 'Cargo.toml 的 package.version 必须为主.次.修订，可带预发布后缀，不能带 v 前缀。'
    }
    return $value
}
$version = Read-PackageVersion (Get-Content -LiteralPath (Join-Path $RepositoryPath 'Cargo.toml') -Raw)
$result = @{ version=$version; build='false'; publish='false'; create_tag='false' }
if ($RefType -eq 'tag') {
    if ($RefName -cne $version) { throw "标签 $RefName 必须与 Cargo.toml 的版本 $version 完全一致（不带 v）。" }
    $result.build='true'; $result.publish='true'
} elseif ($EventName -eq 'workflow_dispatch') {
    $result.build='true'
} else {
    if (!$Before -or $Before -match '^0+$') { Write-Host '没有上次提交，跳过自动发布；下次修改版本号时发布。'; return [pscustomobject]$result }
    if ($Before -notmatch '^[a-fA-F0-9]{40,64}$') { throw '上次提交标识无效' }
    $previous = & git -c "safe.directory=$RepositoryPath" -C $RepositoryPath show "${Before}:Cargo.toml"
    if ($LASTEXITCODE -ne 0) { throw '无法读取推送前的 Cargo.toml，停止自动发布' }
    if ((Read-PackageVersion ($previous -join "`n")) -eq $version) {
        Write-Host '版本号未改变，跳过发布。'
    } else {
        foreach ($tag in @($version, "v$version")) {
            $existing = & git -c "safe.directory=$RepositoryPath" -C $RepositoryPath tag --list $tag
            if ($LASTEXITCODE -ne 0) { throw '读取已有标签失败' }
            if ($existing) { Write-Host "版本 $version 已存在标签 $tag，跳过发布，请使用新版本号。"; return [pscustomobject]$result }
        }
        $result.build='true'; $result.publish='true'; $result.create_tag='true'
    }
}
return [pscustomobject]$result
