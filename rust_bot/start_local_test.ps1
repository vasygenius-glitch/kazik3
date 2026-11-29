$ErrorActionPreference = "Stop"

$winlibsBin = (Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter "dlltool.exe" -ErrorAction SilentlyContinue | Where-Object { $_.FullName -match 'mingw64\\bin\\dlltool\.exe$' } | Select-Object -First 1).DirectoryName
if ($winlibsBin) {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$winlibsBin;$env:PATH"
} else {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
}
$root = Split-Path -Parent $PSScriptRoot
Set-Location (Join-Path $root "rust_bot")

$env:DB_BACKEND = "local"
$env:LOCAL_DB_PATH = (Join-Path $root "rust_bot\data\local_test_db.json")
$env:TELEGRAM_API_URL = "http://127.0.0.1:8081"
$env:BOT_TOKEN = "123456789:LOCAL_PSEUDO_TG_TEST_TOKEN"
$env:CREATOR_ID = "5416583030"
$env:DISABLE_WHITELIST = "true"
$env:PORT = "7860"
$env:WEB_SERVER_HOST = "127.0.0.1"
$env:PSEUDO_TG_PORT = "8081"
$env:V2_WEBAPP_URL = "http://127.0.0.1:7860/app/"
$env:V2_WEB_DIR = (Join-Path $root "v2\web")
$env:ASSETS_ROOT = (Join-Path $root "assets")

Write-Host "Building workspace..." -ForegroundColor Cyan
cargo build --workspace
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "Starting pseudo-tg (http://127.0.0.1:8081)..." -ForegroundColor Green
$pseudoProc = Start-Process -FilePath (Join-Path $root "rust_bot\target\debug\pseudo-tg.exe") -PassThru -NoNewWindow

Start-Sleep -Milliseconds 700

Write-Host "Starting kazik-bot (health: http://127.0.0.1:7860/health)..." -ForegroundColor Green
$botProc = Start-Process -FilePath (Join-Path $root "rust_bot\target\debug\kazik-bot.exe") -PassThru -NoNewWindow

Write-Host ""
Write-Host "=====================================================" -ForegroundColor Yellow
Write-Host "  Pseudo-Telegram UI:  http://127.0.0.1:8081" -ForegroundColor Yellow
Write-Host "  Bot Health / App:    http://127.0.0.1:7860/health" -ForegroundColor Yellow
Write-Host "  Press Enter to stop both servers..." -ForegroundColor Yellow
Write-Host "=====================================================" -ForegroundColor Yellow

try {
    Read-Host | Out-Null
} finally {
    if ($botProc -and !$botProc.HasExited) { Stop-Process -Id $botProc.Id -Force }
    if ($pseudoProc -and !$pseudoProc.HasExited) { Stop-Process -Id $pseudoProc.Id -Force }
    Write-Host "Stopped." -ForegroundColor Cyan
}
