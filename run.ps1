# エディタ（lceditor）を起動する。エンジン（stater）はエディタが別プロセスとして起動する。run.sh の Windows 版。
#   .\run.ps1                     前回最後に開いていたファイルを開く（初回は新規の文書）
#   .\run.ps1 path\to\file.stater 指定したファイルを開く
# エディタを閉じると、エンジンも終了する。
# 別に起動したエンジン（stater --serve）につなぐ場合は $env:LCEDITOR_ENGINE = 'none'; .\run.ps1
# 実行ポリシーでスクリプトが止められる場合は run.cmd を使う。
param([string]$File = '')

$ErrorActionPreference = 'Stop'

function Invoke-Native {
    param([scriptblock]$Command)
    & $Command
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$Root = $PSScriptRoot

if ($File -ne '') {
    if (-not (Test-Path -LiteralPath $File -PathType Leaf)) {
        [Console]::Error.WriteLine("run.ps1: ファイルが見つかりません: $File")
        exit 1
    }
    $File = (Resolve-Path -LiteralPath $File).ProviderPath
}

$prevLocation = Get-Location
$prevOpen = $env:LCEDITOR_OPEN
try {
    Set-Location -LiteralPath $Root

    # エディタが起動するエンジンを、最適化ありでビルドしておく
    Invoke-Native { cargo build --release -p stater }

    # サンプル集がひとつもなければ、Dirt-Samples の入れ方を案内する
    $samples = & .\target\release\stater.exe samples list | Out-String
    if ($samples.Contains('(none)')) {
        Write-Host 'run.ps1: サンプル集がありません。sample("bd:3") などを使うには: .\target\release\stater.exe samples install dirt'
    }

    if (-not (Test-Path -LiteralPath 'editor\node_modules' -PathType Container)) {
        Set-Location -LiteralPath (Join-Path $Root 'editor')
        Invoke-Native { npm install }
    }

    Set-Location -LiteralPath (Join-Path $Root 'editor')
    # ファイルを指定しなければ、エディタが前回のファイル（初回は新規の文書）を開く
    $env:LCEDITOR_OPEN = $File
    Invoke-Native { npm run tauri dev }
}
finally {
    $env:LCEDITOR_OPEN = $prevOpen
    Set-Location -LiteralPath $prevLocation
}
