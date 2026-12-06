# 给 Windows 产物打 Authenticode 签名并当场校验（#450，由 win_x64.yml 调用）。
#
#   pwsh tool/windows-sign.ps1 <文件> [<文件> ...]
#
# 材料从环境变量读（约定见 docs/release/SIGNING.md §3）：
#   CERT_PFX_BASE64  .pfx 的 base64（必需；调用方在它为空时就不该调这个脚本）
#   CERT_PASSWORD    .pfx 口令
#   CERT_SHA1        可选，证书指纹钉：签出来的不是这张证书就失败
#   TIMESTAMP_URL    可选，RFC 3161 时间戳服务，缺省 DigiCert
#
# 从 Flutter 时代 win_x64.yml 的签名步骤抽出来：Slint 版要签两次（先签
# kilikili.exe 再把它打进安装包，最后签安装包本身），同一段逻辑不再复制两份。
#
# 这里走的是 .pfx 那条路。2023-06-01 起 CA/B Forum 要求代码签名证书的私钥存在
# 硬件或云端 HSM 里，新签发的 OV/EV 证书不会是一个能下载的 .pfx——选定云签名
# 供应商后，这里要加一个走 `signtool /dlib` 的分支。详见 SIGNING.md §3.2。
param(
    [Parameter(Mandatory = $true, ValueFromRemainingArguments = $true)]
    [string[]]$Targets
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrEmpty($env:CERT_PFX_BASE64)) {
    throw "CERT_PFX_BASE64 为空：没有证书时不应调用签名脚本"
}

# signtool 随 Windows SDK 安装，路径带版本号，runner 镜像换版本时会变。
$signtool = Get-ChildItem "C:\Program Files (x86)\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object FullName | Select-Object -Last 1
if (-not $signtool) { throw "找不到 signtool.exe" }
Write-Host "signtool: $($signtool.FullName)"

$pfx = Join-Path $env:RUNNER_TEMP "codesign.pfx"
[IO.File]::WriteAllBytes($pfx, [Convert]::FromBase64String($env:CERT_PFX_BASE64))

# 时间戳必须打：证书过期后，已签名的包仍然可信，否则一到期全部失效。
$ts = $env:TIMESTAMP_URL
if ([string]::IsNullOrEmpty($ts)) { $ts = "http://timestamp.digicert.com" }

try {
    foreach ($t in $Targets) {
        if (-not (Test-Path $t)) { throw "待签名文件不存在: $t" }
        & $signtool.FullName sign /f $pfx /p $env:CERT_PASSWORD `
            /fd sha256 /tr $ts /td sha256 /v $t
        if ($LASTEXITCODE -ne 0) { throw "签名失败: $t" }
    }
}
finally {
    Remove-Item $pfx -Force -ErrorAction SilentlyContinue
}

# 签完当场验。/pa 用「授权代码签名」策略，与系统实际校验的一致。
foreach ($t in $Targets) {
    & $signtool.FullName verify /pa /v $t
    if ($LASTEXITCODE -ne 0) { throw "签名校验失败: $t" }
}

# 指纹钉：证书换了而仓库里记的指纹没换，说明发布身份被悄悄替换了。
if (-not [string]::IsNullOrEmpty($env:CERT_SHA1)) {
    $expected = $env:CERT_SHA1.Replace(" ", "").ToUpperInvariant()
    foreach ($t in $Targets) {
        $actual = (Get-AuthenticodeSignature $t).SignerCertificate.Thumbprint
        if ($actual -ne $expected) {
            throw "签名证书指纹与 WINDOWS_CERT_SHA1 不一致（$t）：实际 $actual，期望 $expected"
        }
    }
    Write-Host "证书指纹匹配: $expected"
}
