# 只在临时目录写入模拟授权、模型配置和账本。测试不启动桌面宿主或联网。
$ErrorActionPreference = "Stop"
$oldRoot = $env:LUMI_DATA_DIR
$oldExe = $env:TAROT_TEST_EXE
Push-Location (Join-Path $PSScriptRoot "../../../..")
try {
    $env:LUMI_DATA_DIR = Join-Path ([IO.Path]::GetTempPath()) ("tarot-e2e-" + [guid]::NewGuid())
    $artifacts = cargo test -p plugin-tarot --no-run --message-format=json
    if ($LASTEXITCODE -ne 0) { throw "星语测试构建失败" }
    $env:TAROT_TEST_EXE = $artifacts | ForEach-Object { ConvertFrom-Json -InputObject $_ } |
        Where-Object { $_.target.name -eq "plugin-tarot" -and $_.executable } |
        Select-Object -First 1 -ExpandProperty executable
    if (!$env:TAROT_TEST_EXE) { throw "未找到星语测试程序" }
    cargo test -p lumi-plugin-host --lib tarot_stream_e2e -- --ignored --nocapture --test-threads=1
    if ($LASTEXITCODE -ne 0 -or !(Test-Path -LiteralPath (Join-Path $env:LUMI_DATA_DIR "first-rendered"))) {
        throw "星语流式联调失败，诊断目录 $env:LUMI_DATA_DIR"
    }
} finally {
    $env:LUMI_DATA_DIR = $oldRoot
    $env:TAROT_TEST_EXE = $oldExe
    Pop-Location
}
