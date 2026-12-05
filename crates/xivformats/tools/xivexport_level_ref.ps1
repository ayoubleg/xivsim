# Reference dumps of the trusted C# reader (Waju-Sims/tools/XivExport, Lumina) for the level files of a territory,
# compared by tests/level.rs (XIVSIM_XIVEXPORT_REF overrides the folder; the tests are skipped when a dump is absent).
#
#   powershell -File crates/xivformats/tools/xivexport_level_ref.ps1 [-Bg ex1/02_dra_d2/alx/d2az] [-Name d2az]
#
# Commands: `bglayers <bg>` (Program.cs:662, layer ids, names, instance counts by type) and `bg-vfx <bg>`
# (Vfx/BgVfxDump.cs:11, every instance with its world transform, shared groups expanded to depth 8).
param(
    [string]$Bg = 'ex1/02_dra_d2/alx/d2az',
    [string]$Name = 'd2az',
    [string]$Out = (Join-Path $PSScriptRoot '..\..\..\target-fmt\xivexport-ref\level'),
    [string]$Exe = ''   # default: <WAJU_DIR>\tools\XivExport\bin\Release\net10.0\XivExport.exe (WAJU_DIR from the environment or .env)
)
. (Join-Path $PSScriptRoot '..\..\..\tools\env.ps1')
if (-not $Exe) { $Exe = Join-Path (Get-XivsimVar 'WAJU_DIR' 'Waju-Sims checkout') 'tools\XivExport\bin\Release\net10.0\XivExport.exe' }
$env:DOTNET_SYSTEM_GLOBALIZATION_INVARIANT = '1'
New-Item -ItemType Directory -Force -Path $Out | Out-Null
& $Exe bglayers $Bg | Out-File -Encoding utf8 (Join-Path $Out "bglayers_$Name.txt")
& $Exe bg-vfx $Bg | Out-File -Encoding utf8 (Join-Path $Out "bgvfx_$Name.txt")
