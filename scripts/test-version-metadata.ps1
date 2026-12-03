# 验证真实 ZIP、校验文件、升级描述与发布元数据的一致性。
$ErrorActionPreference = 'Stop'
$fixture = Join-Path $env:TEMP ('kstart-metadata-test-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture | Out-Null
$manifest = Join-Path $fixture 'Cargo.toml'
[IO.File]::WriteAllText($manifest, "[package]`nname = `"kstart`"`nversion = `"9.0.0`"`n")
$notes = "## 升级描述`r`n新增中文搜索`n修复 `"引号`" 和路径 C:\工具\KStart`n" + ('完整说明行。' * 6000)
$notesPath = Join-Path $fixture 'notes.md'
[IO.File]::WriteAllText($notesPath, $notes, [Text.UTF8Encoding]::new($false))
$payload = Join-Path $fixture 'kstart.exe'
[IO.File]::WriteAllText($payload, '测试发行程序')
$archive = Join-Path $fixture 'KStart-9.0.0-windows-x64.zip'
Compress-Archive -LiteralPath $payload -DestinationPath $archive
$hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
"$hash  KStart-9.0.0-windows-x64.zip" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii
$generator = Join-Path $PSScriptRoot 'generate-version-metadata.ps1'
& $generator -NotesPath $notesPath -ArchiveDirectory $fixture -ManifestPath $manifest
$metadataPath = Join-Path $fixture 'version.json'
$result = Get-Content -LiteralPath $metadataPath -Raw -Encoding UTF8 | ConvertFrom-Json
if ($result.version -cne '9.0.0' -or $result.notes -cne $notes -or $result.sha256 -cne $hash -or
    $result.download_url -cne 'https://github.com/makaixcom/KStart/releases/download/9.0.0/KStart-9.0.0-windows-x64.zip' -or
    $result.release_url -cne 'https://github.com/makaixcom/KStart/releases/tag/9.0.0') { throw '元数据与发布文件不一致，或中文换行转义发生变化' }
# 供同一次运行的 Rust 测试验证跨语言读取。
$env:KSTART_VERSION_FIXTURE = $metadataPath
Set-Content -LiteralPath "$archive.sha256" -Value (('0' * 64) + '  KStart-9.0.0-windows-x64.zip') -Encoding ascii
$rejected = $false
try { & $generator -NotesPath $notesPath -ArchiveDirectory $fixture -ManifestPath $manifest } catch { $rejected = $true }
if (!$rejected) { throw '校验文件与 ZIP 不一致时应拒绝生成' }
"$hash  KStart-9.0.0-windows-x64.zip" | Set-Content -LiteralPath "$archive.sha256" -Encoding ascii
[IO.File]::WriteAllText($notesPath, ' ')
$rejected = $false
try { & $generator -NotesPath $notesPath -ArchiveDirectory $fixture -ManifestPath $manifest } catch { $rejected = $true }
if (!$rejected) { throw '空升级描述应拒绝生成' }
Write-Output '版本文件验证通过：ZIP、SHA256、版本、固定地址、完整中文多行描述与 JSON 转义。'
