# Reference dumps of the trusted C# reader (Waju-Sims/tools/XivExport) for every .mdl, .mtrl and .eid present under
# packs/*/game, read by XivExport from the installed game (Lumina, sqpack). The Rust tests in tests/models.rs compare
# our readers with these dumps (XIVSIM_XIVEXPORT_REF overrides the folder; the tests are skipped when it is absent).
#
#   powershell -File crates/xivformats/tools/xivexport_ref.ps1 [-Out <dir>] [-Dll <XivExport.dll>]
#
# Commands used (Waju-Sims/tools/XivExport): mdl-submeshes (Anim/ProgramPlayers.cs:112), mdl-bbox
# (Anim/ProgramSizes.cs:74), mtrl-json (Anim/ProgramPlayers.cs:222), eid-export (Vfx/VfxEid.cs).
param(
    [string]$Out = (Join-Path $PSScriptRoot '..\..\..\target-fmt\xivexport-ref'),
    [string]$Dll = '',   # default: <WAJU_DIR>\tools\XivExport\bin\Release\net10.0\XivExport.dll (WAJU_DIR from the environment or .env)
    # Only the per-model dumps, last file first: a second instance run with -Reverse halves the time.
    [switch]$Reverse
)
. (Join-Path $PSScriptRoot '..\..\..\tools\env.ps1')
if (-not $Dll) { $Dll = Join-Path (Get-XivsimVar 'WAJU_DIR' 'Waju-Sims checkout') 'tools\XivExport\bin\Release\net10.0\XivExport.dll' }
$ErrorActionPreference = 'Continue'
$env:DOTNET_SYSTEM_GLOBALIZATION_INVARIANT = '1'   # '.' decimal separator in mdl-bbox
$root = Resolve-Path (Join-Path $PSScriptRoot '..\..\..')
New-Item -ItemType Directory -Force -Path "$Out\mdl", "$Out\eid" | Out-Null

function GamePaths($ext) {
    foreach ($pack in Get-ChildItem (Join-Path $root 'packs') -Directory) {
        $g = Join-Path $pack.FullName 'game'
        if (-not (Test-Path $g)) { continue }
        Get-ChildItem $g -Recurse -File -Filter "*.$ext" | ForEach-Object { $_.FullName.Substring($g.Length + 1).Replace('\', '/') }
    }
}
function Key($p) { $p.Replace('/', '__') }

$mdls = @(GamePaths 'mdl' | Sort-Object -Unique)
$mtrls = @(GamePaths 'mtrl' | Sort-Object -Unique)
$eids = @(GamePaths 'eid' | Sort-Object -Unique)
Write-Host "mdl $($mdls.Count), mtrl $($mtrls.Count), eid $($eids.Count)"

$order = if ($Reverse) { [array]::Reverse($mdls); $mdls } else { $mdls }
foreach ($p in $order) {
    $o = Join-Path "$Out\mdl" ((Key $p) + '.json')
    if (Test-Path $o) { if ($Reverse) { break } else { continue } }
    & dotnet $Dll mdl-submeshes $p $o 2>&1 | Out-Null
    if (-not (Test-Path $o)) { Write-Host "mdl-submeshes failed: $p" }
}
if ($Reverse) { Write-Host "reverse pass done"; exit 0 }
& dotnet $Dll mdl-bbox @mdls 2>&1 | Out-File -Encoding utf8 "$Out\mdl_bbox.txt"
& dotnet $Dll mtrl-json "$Out\mtrl.json" @mtrls 2>&1 | Out-Null
foreach ($p in $eids) {
    & dotnet $Dll eid-export $p (Join-Path "$Out\eid" ((Key $p) + '.json')) 2>&1 | Out-Null
}
Write-Host "done -> $Out"
