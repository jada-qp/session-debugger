$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location $root
try {
	cargo build --release
	New-Item -ItemType Directory -Force -Path (Join-Path $root "dist") | Out-Null
	Copy-Item (Join-Path $root "target\release\session-debugger.exe") (Join-Path $root "dist\session-debugger.exe") -Force
	Copy-Item (Join-Path $root "target\release\session-debugger.exe") (Join-Path $root "dist\relogin.exe") -Force
	Write-Host "EXE: $(Join-Path $root 'dist\session-debugger.exe')"
	Write-Host "RELOGIN: $(Join-Path $root 'dist\relogin.exe')"
} finally {
	Pop-Location
}
