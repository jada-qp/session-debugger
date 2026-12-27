# publish.ps1 — build session-debugger.exe and publish it as the newest GitHub release asset.
# The mod loader points at:
#   https://github.com/<owner>/<repo>/releases/latest/download/session-debugger.exe
# Every publish creates a new release marked "latest", so the URL above always serves the newest build.
#
# Requires: gh CLI authenticated (gh auth login), git repo pushed to GitHub.
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\publish.ps1 -Repo owner/name
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\publish.ps1 -Repo owner/name -Tag native-v1.0.1

param(
    [Parameter(Mandatory = $true)][string]$Repo,
    [string]$Tag = "",
    [string]$Asset = "session-debugger.exe",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

if (-not $SkipBuild) {
    & powershell -NoProfile -ExecutionPolicy Bypass -File .\build.ps1
    if ($LASTEXITCODE -ne 0) { throw "build failed" }
}

$exe = Join-Path $root "dist\$Asset"
if (-not (Test-Path $exe)) { throw "missing $exe" }

$version = "1.0.0"
if (Test-Path "Cargo.toml") {
    $m = Select-String -Path "Cargo.toml" -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
    if ($m) { $version = $m.Matches[0].Groups[1].Value }
}
if ([string]::IsNullOrWhiteSpace($Tag)) {
    $Tag = "native-v$version-" + (Get-Date -Format "yyyyMMdd-HHmmss")
}

$hash = (Get-FileHash -Algorithm SHA256 -Path $exe).Hash.ToLowerInvariant()
$size = (Get-Item $exe).Length

$assets = @($exe)
$relogin = Join-Path $root "dist\relogin.exe"
if (Test-Path $relogin) { $assets += $relogin }

Write-Host "Publishing $Asset ($size bytes, sha256 $hash) to $Repo tag $Tag"

& gh release create $Tag @assets `
    --repo $Repo `
    --title "Native debugger $version" `
    --notes "session-debugger.exe $version`n`nsha256: $hash" `
    --latest
if ($LASTEXITCODE -ne 0) { throw "gh release create failed" }

$url = "https://github.com/$Repo/releases/latest/download/$Asset"
Write-Host "Latest URL: $url"
Write-Host "Loader constant: public static final String DOWNLOAD_URL = `"$url`";"
Write-Host "Optional pin:    public static final String SHA256 = `"$hash`";"
