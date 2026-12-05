# Reference dumps of the trusted C# TMB reader (Waju-Sims/tools/XivExport, command tmb-dump, Vfx/VfxTmbCommands.cs)
# for every .tmb present under packs/*/game, read by XivExport from the installed game (Lumina, sqpack).
# tests/anim.rs compares our TMB reader with these dumps (XIVSIM_XIVEXPORT_REF overrides the folder; the test is
# skipped when it is absent).
#
#   powershell -File crates/xivformats/tools/xivexport_tmb_ref.ps1 [-Out <dir>] [-Dll <XivExport.dll>]
param(
    [string]$Out = (Join-Path $PSScriptRoot '..\..\..\target-fmt\xivexport-ref'),
    [string]$Dll = ''   # default: <WAJU_DIR>\tools\XivExport\bin\Release\net10.0\XivExport.dll (WAJU_DIR from the environment or .env)
)
. (Join-Path $PSScriptRoot '..\..\..\tools\env.ps1')
if (-not $Dll) { $Dll = Join-Path (Get-XivsimVar 'WAJU_DIR' 'Waju-Sims checkout') 'tools\XivExport\bin\Release\net10.0\XivExport.dll' }
$ErrorActionPreference = 'Continue'
$env:DOTNET_SYSTEM_GLOBALIZATION_INVARIANT = '1'
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
New-Item -ItemType Directory -Force -Path "$Out\tmb" | Out-Null

$paths = @(foreach ($pack in Get-ChildItem (Join-Path $root 'packs') -Directory) {
    $g = Join-Path $pack.FullName 'game'
    if (-not (Test-Path $g)) { continue }
    Get-ChildItem $g -Recurse -File -Filter '*.tmb' | ForEach-Object { $_.FullName.Substring($g.Length + 1).Replace('\', '/') }
}) | Sort-Object -Unique
Write-Host "tmb $($paths.Count)"
foreach ($p in $paths) {
    $o = Join-Path "$Out\tmb" ($p.Replace('/', '__') + '.txt')
    if (Test-Path $o) { continue }
    $text = & dotnet $Dll tmb-dump $p 2>&1
    if ($LASTEXITCODE -ne 0) { Write-Host "tmb-dump failed: $p"; continue }
    [System.IO.File]::WriteAllText($o, (($text | ForEach-Object { "$_" }) -join "`n") + "`n")
}
Write-Host "done -> $Out\tmb"
