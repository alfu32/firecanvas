# Authenticode-sign one file with the publisher certificate (D-030).
# Used by the Tauri bundler (signCommand) and by msix.ps1.
# Expects FC_PFX (path to the .pfx) and FC_PFX_PASSWORD in the environment.
param([Parameter(Mandatory = $true)][string]$File)
$ErrorActionPreference = 'Stop'

# A Bun-compiled executable carries its program appended to the file; adding a
# signature breaks it. The script host is covered by the package signature.
if ((Split-Path $File -Leaf) -like 'firecanvas-script-host*') {
    Write-Host "not signing the script host: $File"
    exit 0
}

$signtool = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\signtool.exe" |
    Sort-Object FullName | Select-Object -Last 1
if (-not $signtool) { throw 'signtool.exe not found (Windows SDK)' }

foreach ($attempt in 1..3) {
    & $signtool.FullName sign /fd SHA256 /f $env:FC_PFX /p $env:FC_PFX_PASSWORD `
        /tr http://timestamp.digicert.com /td SHA256 /d FireCanvas $File
    if ($LASTEXITCODE -eq 0) { exit 0 }
    Start-Sleep -Seconds (5 * $attempt)   # timestamp servers are occasionally busy
}
throw "signing failed: $File"
