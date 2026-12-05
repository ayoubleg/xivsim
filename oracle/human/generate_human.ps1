<#
Human-seat oracle journals: the Godot TEA sim run WITHOUT --spectate (the --oracle-role= seat is a keyboard seat) with a
scripted input file (--oracle-input=, waju-sim/extensions/oracle/tea_oracle_input.gd on branch oracle-export).
Prerequisite: Waju-Sims on branch oracle-export (git -C <Waju-Sims checkout> switch oracle-export; switch back to tea after).
Output: oracle\human\<name>.jsonl (not versioned, like every journal); inputs: oracle\human\inputs\*.txt (versioned).
#>
param(
    # Godot 4 mono console executable (default: environment variable GODOT_EXE); project folder of the reference sim (WAJU_PROJECT, else <WAJU_DIR>\waju-sim); both can come from .env
    [string]$Godot = '',
    [string]$Waju = '',
    [string]$Role = 'r1',
    [int]$Parallel = 6,
    [string]$Only = ''
)
$ErrorActionPreference = 'Stop'
# loads .env (never overwrites a set variable)
. (Join-Path $PSScriptRoot '..\..\tools\env.ps1')
if (-not $Godot) { $Godot = $env:GODOT_EXE }
if (-not $Waju) { $Waju = $env:WAJU_PROJECT }
if (-not $Waju -and $env:WAJU_DIR) { $Waju = Join-Path $env:WAJU_DIR 'waju-sim' }
if (-not $Godot -or -not $Waju) { throw 'Set -Godot / -Waju (or the environment variables GODOT_EXE / WAJU_PROJECT).' }
$here = $PSScriptRoot
$inputs = Join-Path $here 'inputs'
$tmp = Join-Path $env:TEMP 'xivsim_oracle_human'
New-Item -ItemType Directory -Force $tmp | Out-Null

# name, phase, mechanic index (1-based, Godot --mech=), input file
$runs = @(
    @('p1_m3_protean_1__still', 1, 3, 'still.txt'),
    @('p1_m5_throttle__walk', 1, 5, 'p1_m5_throttle__walk.txt'),
    @('p2_m3_missiles_enumeration__still', 2, 3, 'still.txt'),
    @('p2_m3_missiles_enumeration__walk', 2, 3, 'p2_m3_missiles__walk.txt'),
    @('p2_m3_missiles_enumeration__exit_s', 2, 3, 'p2_m3_exit_s.txt'),
    @('p2_m3_missiles_enumeration__exit_sd', 2, 3, 'p2_m3_exit_sd.txt'),
    @('p2_m3_missiles_enumeration__exit_sa', 2, 3, 'p2_m3_exit_sa.txt'),
    @('p3_m1_temporal_stasis__still', 3, 1, 'still.txt'),
    @('p3_m2_chastening_heat_divine_spear__still', 3, 2, 'still.txt'),
    @('p3_m2_chastening_heat_divine_spear__walk', 3, 2, 'p3_m2_chastening__walk.txt'),
    @('p4_m2_optical_sight__still', 4, 2, 'still.txt'),
    @('p4_m4_ordained_capital_punishment_1__still', 4, 4, 'still.txt'),
    @('p4_m4_ordained_capital_punishment_1__walk', 4, 4, 'p4_m4_ocp1__walk.txt')
)
if ($Only -ne '') { $runs = @($runs | Where-Object { $_[0] -like "*$Only*" }) }
$launcher = 'res://extensions/oracle/tea_oracle.gd'
$active = @()
foreach ($r in $runs) {
    while (@($active | Where-Object { -not $_.HasExited }).Count -ge $Parallel) { Start-Sleep -Milliseconds 500 }
    $out = Join-Path $here ($r[0] + '.jsonl')
    if (Test-Path $out) { Remove-Item $out }
    $inp = Join-Path $inputs $r[3]
    $argList = @('--headless', '--fixed-fps', '60', '--path', "`"$Waju`"", '--script', $launcher, '--',
        '--quit-at-end', '--test', '--strat=LPDU', '--seed=1', "--oracle-role=$Role",
        "--phase=$($r[1])", "--mech=$($r[2])", "`"--oracle-input=$inp`"", "`"--oracle-out=$out`"")
    $log = Join-Path $tmp ($r[0] + '.log'); $err = Join-Path $tmp ($r[0] + '.err')
    $active += Start-Process -FilePath $Godot -ArgumentList $argList -RedirectStandardOutput $log -RedirectStandardError $err -WindowStyle Hidden -PassThru
}
$active | Wait-Process
foreach ($r in $runs) {
    $out = Join-Path $here ($r[0] + '.jsonl')
    if (-not (Test-Path $out)) { Write-Host "MISSING $($r[0])"; continue }
    $last = Get-Content $out -Tail 1 | ConvertFrom-Json
    Write-Host ('{0}: ended={1} fail_count={2} dead={3}' -f $r[0], $last.ended, $last.fail_count, ($last.dead -join ','))
}
