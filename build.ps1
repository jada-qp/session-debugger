$ErrorActionPreference = "Stop"

$root = Split-Path -Parent $MyInvocation.MyCommand.Path
Push-Location $root
try {
	cargo build --release
	if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
	New-Item -ItemType Directory -Force -Path (Join-Path $root "dist") | Out-Null
	Copy-Item (Join-Path $root "target\release\session-debugger.exe") (Join-Path $root "dist\session-debugger.exe") -Force
	Write-Host "EXE: $(Join-Path $root 'dist\session-debugger.exe')"
} finally {
	Pop-Location
}
