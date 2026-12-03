# 使用隔离仓库验证版本变更、标签冲突及手动构建，不修改项目标签。
$ErrorActionPreference = 'Stop'
$fixture = Join-Path ([IO.Path]::GetTempPath()) ('kstart-version-test-' + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $fixture | Out-Null
function Invoke-VersionGit([string[]]$GitArguments) {
    $result = & git -C $fixture -c "safe.directory=$($fixture.Replace('\','/'))" -c user.name=KStart -c user.email=test@example.invalid -c commit.gpgsign=false @GitArguments
    if ($LASTEXITCODE -ne 0) { throw '测试仓库 Git 操作失败' }
    return $result
}
function Set-TestVersion([string]$Version) {
    [IO.File]::WriteAllText((Join-Path $fixture 'Cargo.toml'), "[package]`nname = `"kstart`"`nversion = `"$Version`"`n")
}
function Assert-Version([bool]$Condition, [string]$Message) { if (!$Condition) { throw $Message } }
$resolver = Join-Path $PSScriptRoot 'resolve-release-version.ps1'
Invoke-VersionGit -GitArguments @('init','--quiet')
Set-TestVersion '0.3.3'
Invoke-VersionGit -GitArguments @('add','Cargo.toml')
Invoke-VersionGit -GitArguments @('commit','--quiet','-m','初版')
$before = Invoke-VersionGit -GitArguments @('rev-parse','HEAD')
$result = & $resolver -RepositoryPath $fixture -Before $before
Assert-Version ($result.build -eq 'false') '版本未改变不应发布'
Set-TestVersion '0.3.4'
$result = & $resolver -RepositoryPath $fixture -Before $before
Assert-Version ($result.version -ceq '0.3.4' -and $result.create_tag -eq 'true' -and $result.publish -eq 'true') '版本改变应创建无 v 标签并发布'
Invoke-VersionGit -GitArguments @('tag','0.3.4')
$result = & $resolver -RepositoryPath $fixture -Before $before
Assert-Version ($result.build -eq 'false') '已有标签应跳过，不得覆盖'
Set-TestVersion '0.3.5'
Invoke-VersionGit -GitArguments @('tag','v0.3.5')
$result = & $resolver -RepositoryPath $fixture -Before $before
Assert-Version ($result.build -eq 'false') '历史带 v 标签也应防止重复版本发布'
$result = & $resolver -RepositoryPath $fixture -EventName workflow_dispatch
Assert-Version ($result.build -eq 'true' -and $result.publish -eq 'false') '手动分支运行只应生成构建产物'
$result = & $resolver -RepositoryPath $fixture -RefType tag -RefName '0.3.5'
Assert-Version ($result.publish -eq 'true' -and $result.create_tag -eq 'false') '显式无 v 标签应发布但不重复创建标签'
$rejected = $false
try { & $resolver -RepositoryPath $fixture -RefType tag -RefName 'v0.3.5' | Out-Null } catch { $rejected = $true }
Assert-Version $rejected '新发布应拒绝带 v 标签'
$rejected = $false
try { & $resolver -RepositoryPath $fixture -RefType tag -RefName '0.3.6' | Out-Null } catch { $rejected = $true }
Assert-Version $rejected '标签与内置版本不一致应拒绝'
$result = & $resolver -RepositoryPath $fixture -Before ('0' * 40)
Assert-Version ($result.publish -eq 'false') '首次推送不应意外发布'
Write-Output '自动发布规则验证通过：版本变更、普通提交、无 v 标签、已有标签、历史标签、手动构建、标签匹配及首次推送。'
