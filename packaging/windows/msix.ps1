# Pack the built app as an MSIX and sign it when FC_PFX is set (D-030).
# Run after `tauri build`, from the repository root.
param(
    [Parameter(Mandatory = $true)][string]$Version,   # semantic version X.Y.Z
    [string]$OutDir = 'dist/release'
)
$ErrorActionPreference = 'Stop'

if ($Version -notmatch '^(\d+)\.(\d+)\.(\d+)') { throw "not a semantic version: $Version" }
# The Microsoft Store rejects a package version starting with 0 and reserves the
# fourth part, so X.Y.Z becomes 1.(X*1000+Y).Z.0 — still increasing with semver.
$msixVersion = '1.{0}.{1}.0' -f ([int]$Matches[1] * 1000 + [int]$Matches[2]), [int]$Matches[3]

$stage = Join-Path ([IO.Path]::GetTempPath()) "firecanvas-msix"
Remove-Item $stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$stage/Assets", $OutDir | Out-Null
Copy-Item 'target/release/firecanvas.exe' $stage
Copy-Item 'script-runtime/dist' "$stage/dist" -Recurse
foreach ($logo in 'StoreLogo', 'Square150x150Logo', 'Square44x44Logo') {
    Copy-Item "src-tauri/icons/$logo.png" "$stage/Assets/"
}
(Get-Content 'packaging/windows/AppxManifest.xml' -Raw).Replace('@VERSION@', $msixVersion) |
    Set-Content "$stage/AppxManifest.xml" -Encoding utf8

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\*\x64\makeappx.exe" |
    Sort-Object FullName | Select-Object -Last 1
if (-not $makeappx) { throw 'makeappx.exe not found (Windows SDK)' }

$package = Join-Path $OutDir "FireCanvas_${Version}_x64.msix"
& $makeappx.FullName pack /o /d $stage /p $package
if ($LASTEXITCODE -ne 0) { throw 'makeappx failed' }

if ($env:FC_PFX) {
    & "$PSScriptRoot/sign.ps1" $package
} else {
    Write-Warning 'no certificate: the MSIX is unsigned and cannot be installed by sideloading'
}
Write-Host "built $package (package version $msixVersion)"
