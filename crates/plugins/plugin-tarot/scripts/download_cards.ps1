<#
.SYNOPSIS
    一键下载全套 78 张 1909 经典韦特公版塔罗原画到 assets/cards/ 目录（支持断点续传与双源回退）。
#>
[CmdletBinding()]
param(
    [string]$OutDir = (Join-Path $PSScriptRoot "..\assets\cards")
)

$ErrorActionPreference = "Continue"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$MajorFiles = @(
    @("major_0",  "RWS_Tarot_00_Fool.jpg",            "ar00"),
    @("major_1",  "RWS_Tarot_01_Magician.jpg",        "ar01"),
    @("major_2",  "RWS_Tarot_02_High_Priestess.jpg",  "ar02"),
    @("major_3",  "RWS_Tarot_03_Empress.jpg",         "ar03"),
    @("major_4",  "RWS_Tarot_04_Emperor.jpg",         "ar04"),
    @("major_5",  "RWS_Tarot_05_Hierophant.jpg",      "ar05"),
    @("major_6",  "RWS_Tarot_06_Lovers.jpg",          "ar06"),
    @("major_7",  "RWS_Tarot_07_Chariot.jpg",         "ar07"),
    @("major_8",  "RWS_Tarot_08_Strength.jpg",        "ar08"),
    @("major_9",  "RWS_Tarot_09_Hermit.jpg",          "ar09"),
    @("major_10", "RWS_Tarot_10_Wheel_of_Fortune.jpg","ar10"),
    @("major_11", "RWS_Tarot_11_Justice.jpg",         "ar11"),
    @("major_12", "RWS_Tarot_12_Hanged_Man.jpg",      "ar12"),
    @("major_13", "RWS_Tarot_13_Death.jpg",           "ar13"),
    @("major_14", "RWS_Tarot_14_Temperance.jpg",      "ar14"),
    @("major_15", "RWS_Tarot_15_Devil.jpg",           "ar15"),
    @("major_16", "RWS_Tarot_16_Tower.jpg",           "ar16"),
    @("major_17", "RWS_Tarot_17_Star.jpg",            "ar17"),
    @("major_18", "RWS_Tarot_18_Moon.jpg",            "ar18"),
    @("major_19", "RWS_Tarot_19_Sun.jpg",             "ar19"),
    @("major_20", "RWS_Tarot_20_Judgement.jpg",       "ar20"),
    @("major_21", "RWS_Tarot_21_World.jpg",           "ar21")
)

$Suits = @(
    @("wands",     "Wands",  "wa"),
    @("cups",      "Cups",   "cu"),
    @("swords",    "Swords", "sw"),
    @("pentacles", "Pents",  "pe")
)
$StRanks = @("ac","02","03","04","05","06","07","08","09","10","pa","kn","qu","ki")

$Items = @()
foreach ($m in $MajorFiles) {
    $Items += @{
        Id   = $m[0]
        Wiki = "https://commons.wikimedia.org/wiki/Special:FilePath/$($m[1])?width=420"
        St   = "https://www.sacred-texts.com/tarot/pkt/img/$($m[2]).jpg"
    }
}
foreach ($s in $Suits) {
    for ($i = 1; $i -le 14; $i++) {
        $num = $i.ToString("00")
        $Items += @{
            Id   = "$($s[0])_$i"
            Wiki = "https://commons.wikimedia.org/wiki/Special:FilePath/$($s[1])$num.jpg?width=420"
            St   = "https://www.sacred-texts.com/tarot/pkt/img/$($s[2])$($StRanks[$i-1]).jpg"
        }
    }
}

$Headers = @{ "User-Agent" = "LumiTarotDownloader/1.0 (+https://github.com/a1755252380/Lumi)" }
$Ok = 0
$Skip = 0
$Fail = 0
$Total = $Items.Count

for ($idx = 0; $idx -lt $Total; $idx++) {
    $item = $Items[$idx]
    $dst = Join-Path $OutDir "$($item.Id).jpg"
    if ((Test-Path $dst) -and ((Get-Item $dst).Length -gt 2048)) {
        $Skip++
        continue
    }

    Write-Host ("[{0}/{1}] Downloading {2} ..." -f ($idx + 1), $Total, $item.Id) -NoNewline
    $downloaded = $false
    foreach ($url in @($item.Wiki, $item.St)) {
        try {
            Invoke-WebRequest -Uri $url -OutFile $dst -Headers $Headers -TimeoutSec 20 -UseBasicParsing
            if ((Test-Path $dst) -and ((Get-Item $dst).Length -gt 2048)) {
                $downloaded = $true
                break
            }
        } catch {
            if (Test-Path $dst) { Remove-Item $dst -Force -ErrorAction SilentlyContinue }
        }
    }
    if ($downloaded) {
        Write-Host " OK" -ForegroundColor Green
        $Ok++
    } else {
        Write-Host " FAILED" -ForegroundColor Red
        $Fail++
    }
    Start-Sleep -Milliseconds 120
}

Write-Host ""
Write-Host ("完成！成功下载: {0}，已存在跳过: {1}，失败: {2}。保存目录: {3}" -f $Ok, $Skip, $Fail, (Resolve-Path $OutDir).Path) -ForegroundColor Cyan
