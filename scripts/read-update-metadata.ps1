# 由 Rust 后台线程作为 -Command 执行，使用 UTF-8 原始字节，兼容 Windows PowerShell 5.1。
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
$ProgressPreference = 'SilentlyContinue'
try {
    $response = Invoke-WebRequest -UseBasicParsing -Uri 'https://github.com/makaixcom/KStart/releases/latest/download/version.json' -Headers @{'User-Agent'='KStart'} -TimeoutSec 30
    $bytes = $response.RawContentStream.ToArray()
    if ($bytes.Length -gt 4MB) { throw 'version.json 超过 4MB，无法读取' }
    [Text.UTF8Encoding]::new($false, $true).GetString($bytes)
} catch {
    $status = $_.Exception.Response.StatusCode
    if ([int]$status -eq 404) { throw '最新正式 Release 尚未提供 version.json，请到 Release 页面手动下载。' }
    throw "读取升级版本文件失败（网络、HTTP 或编码错误）：$($_.Exception.Message)"
}
