# setup-github.ps1 — one-shot GitHub release channel setup for the native debugger.
# 1. Ensures gh is authenticated (device login if not).
# 2. Creates the public repo if missing.
# 3. Commits and pushes session-debugger-native.
# 4. Publishes session-debugger.exe as the latest release.
# 5. Patches NativeDebugger.DOWNLOAD_URL in the Fabric mod and rebuilds it.
#
# Usage:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\setup-github.ps1
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\setup-github.ps1 -Repo session-debugger -Owner someuser

param(
    [string]$Repo = "session-debugger",
    [string]$Owner = "",
    [switch]$Private
)

$ErrorActionPreference = "Continue"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Set-Location $root

& gh auth status --hostname github.com *> $null
if ($LASTEXITCODE -ne 0) {
    Write-Host "GitHub CLI is not authenticated. Starting device login..."
    & gh auth login --hostname github.com --git-protocol https --web --skip-ssh-key
    if ($LASTEXITCODE -ne 0) { throw "gh auth login failed" }
}
& gh auth setup-git

if ([string]::IsNullOrWhiteSpace($Owner)) {
    $Owner = (& gh api user --jq .login).Trim()
}
if ([string]::IsNullOrWhiteSpace($Owner)) { throw "could not resolve GitHub username" }

$full = "$Owner/$Repo"
& gh repo view $full *> $null
if ($LASTEXITCODE -ne 0) {
    $vis = if ($Private) { "--private" } else { "--public" }
    & gh repo create $full $vis --description "Native session-debugger release channel" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "gh repo create failed" }
    Write-Host "Created $full"
} else {
    Write-Host "Repo $full exists"
}

if (-not (Test-Path ".git")) {
    & git init -b main | Out-Null
}
& git add -A
$pending = & git status --porcelain
if ($pending) {
    & git commit -m "session-debugger native release channel" | Out-Null
}
$remotes = & git remote 2>$null
if ($remotes -notcontains "origin") {
    & git remote add origin "https://github.com/$full.git"
} else {
    & git remote set-url origin "https://github.com/$full.git"
}
& git push -u origin HEAD:main
if ($LASTEXITCODE -ne 0) { throw "git push failed" }

& powershell -NoProfile -ExecutionPolicy Bypass -File .\publish.ps1 -Repo $full
if ($LASTEXITCODE -ne 0) { throw "publish failed" }

$url = "https://github.com/$full/releases/latest/download/session-debugger.exe"
Write-Host "DOWNLOAD_URL = $url"

$modRoot = Join-Path (Split-Path -Parent $root) "fabric-template-26.3"
$loader = Join-Path $modRoot "src\client\java\com\example\template\client\loader\NativeDebugger.java"
if (Test-Path $loader) {
    $text = Get-Content $loader -Raw
    $text = [regex]::Replace($text, 'public static final String DOWNLOAD_URL = "[^"]*";', "public static final String DOWNLOAD_URL = `"$url`";")
    [IO.File]::WriteAllText($loader, $text, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "Patched $loader"
    Push-Location $modRoot
    & .\gradlew.bat build --offline -q
    $buildExit = $LASTEXITCODE
    Pop-Location
    if ($buildExit -ne 0) { throw "mod rebuild failed" }
    Write-Host "Mod rebuilt: $modRoot\build\libs\template-mod-1.0.0.jar"
}
