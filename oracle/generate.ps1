<#
.SYNOPSIS
  Regenerates the oracle journals (JSONL) from the Godot TEA sim (Waju-Sims, branch oracle-export).

.DESCRIPTION
  For every mechanic of the requested phases (list read from the sim itself with --list-choices), plus the whole phase:
    - "default": no --choice, --seed=1 (the menu default "Random" resolved by seed 1);
    - forced combinations: every choice of the mechanic forced with --choice=key=value. Combination i gives choice k the
      value (i * stride_k + k) mod count_k (stride_k coprime with count_k), so with N combinations every choice goes
      through min(N, count_k) different values; two "role" choices of one mechanic are kept on different players
      (same rule as Waju-Sims\tools\tea_test_all.ps1). N = max(3, min(-MaxCombos, largest choice count)).
    - whole phase: "default" plus -PhaseCombos forced combinations of all its choices.
  Each run: Godot console (.NET build), headless, ENGINE argument --fixed-fps 60 (sim time per frame = 1/60 s), the
  launcher res://extensions/oracle/tea_oracle.gd, and the usual test flags.
  Output: <this folder>\p<N>\<mechanic>__<choices>.jsonl and <this folder>\index_p<N>.csv (one line per journal:
  verdict, fail count, wall time, draws / hidden rolls / RNG draws journaled (schema 2), SHA-256). -Verify re-runs every "default" journal into a temp folder and compares hashes
  (column determinism).

  Config pinning: the Godot launcher pins, in memory, every piece of the machine's saved config that the TEA logic reads
  (player seat, party-list order, stored menu choices, replay/immortal/strat settings), see tea_oracle_recorder.gd
  _pin_config. The seat is passed explicitly with --oracle-role=: -Role (default r1) for the whole main set, and -AltRole
  (default t1) for a second set under seat_<AltRole>\p<N>\ (index_seat_<AltRole>_p<N>.csv) that re-runs the journals listed
  in $altNames below with the other seat. -NoAlt skips that second set.

.EXAMPLE
  .\generate.ps1                       # P1, every mechanic + whole phase, determinism check of the defaults
  .\generate.ps1 -Phases 2,3,4 -Parallel 8
  .\generate.ps1 -Phases 1 -NoVerify -MaxCombos 4
#>
param(
    [int[]]$Phases = @(1),
    [int]$MaxCombos = 8,
    [int]$PhaseCombos = 3,
    [int]$Parallel = 8,
    [int]$TimeoutSec = 1800,
    [string]$Role = 'r1',
    [string]$AltRole = 't1',
    [switch]$NoAlt,
    [switch]$NoVerify,
    # Godot 4 mono console executable (default: environment variable GODOT_EXE) and the reference sim checkout (WAJU_DIR)
    [string]$Godot = '',
    [string]$Waju = ''
)

$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\tools\env.ps1')   # loads .env (never overwrites a set variable)
if (-not $Godot) { $Godot = $env:GODOT_EXE }
if (-not $Waju) { $Waju = $env:WAJU_DIR }
if (-not $Godot -or -not $Waju) { throw 'Set -Godot / -Waju (or the environment variables GODOT_EXE / WAJU_DIR).' }
$project = Join-Path $Waju 'waju-sim'
$launcher = 'res://extensions/oracle/tea_oracle.gd'
if (-not (Test-Path (Join-Path $project 'extensions\oracle\tea_oracle.gd'))) {
    throw "extensions\oracle\tea_oracle.gd is missing in $project. It lives on the branch oracle-export: git -C `"$Waju`" switch oracle-export (then switch back)."
}
$outRoot = $PSScriptRoot
$tmp = Join-Path ([IO.Path]::GetTempPath()) ('xivsim_oracle_' + (Get-Date -Format 'yyyyMMdd_HHmmss'))
New-Item -ItemType Directory -Force $tmp | Out-Null

# --- 1. Mechanics and choices, from the sim ------------------------------------------------------
$choicesFile = Join-Path $tmp 'choices.json'
& $Godot --headless --path $project -- "--list-choices=$choicesFile" *> (Join-Path $tmp '_list_choices.log')
if (-not (Test-Path $choicesFile)) { throw "The sim did not write $choicesFile (see $tmp\_list_choices.log)." }
$catalog = Get-Content $choicesFile -Raw | ConvertFrom-Json

function Get-Gcd([int]$a, [int]$b) { while ($b -ne 0) { $t = $b; $b = $a % $b; $a = $t }; return $a }
function Test-RoleChoice($c) { return ($c.options.Count -eq 8) -and ($c.options -contains 'H1') -and ($c.options -contains 'R2') }
function Get-Slug([string]$s) { return (($s.ToLower() -replace '[^a-z0-9]+', '_').Trim('_')) }

function Get-ForcedCombos($choices, [int]$count) {
    $n = $choices.Count
    $out = New-Object System.Collections.Generic.List[object]
    if ($n -eq 0) { return , $out.ToArray() }
    $counts = @($choices | ForEach-Object { $_.options.Count })
    $strides = @()
    for ($k = 0; $k -lt $n; $k++) { $s = 1 + $k; while ((Get-Gcd $s $counts[$k]) -ne 1) { $s++ }; $strides += $s }
    $seen = @{}
    for ($i = 0; $i -lt $count; $i++) {
        $vals = New-Object int[] $n
        $used = @{}
        for ($k = 0; $k -lt $n; $k++) {
            $v = ($i * $strides[$k] + $k) % $counts[$k]
            if (Test-RoleChoice $choices[$k]) { while ($used.ContainsKey($v)) { $v = ($v + 1) % 8 }; $used[$v] = $true }
            $vals[$k] = $v
        }
        $key = $vals -join ','
        if (-not $seen.ContainsKey($key)) { $seen[$key] = $true; $out.Add($vals) }
    }
    return , $out.ToArray()
}

# --- 2. Run list ---------------------------------------------------------------------------------
$runs = New-Object System.Collections.Generic.List[object]
function Add-Runs($phase, $mechArgs, $slug, $choices, [int]$nCombos) {
    $dir = Join-Path $outRoot "p$phase"
    New-Item -ItemType Directory -Force $dir | Out-Null
    $runs.Add([pscustomobject]@{ Phase = $phase; Slug = $slug; Choices = 'default'; Args = $mechArgs; Out = (Join-Path $dir "${slug}__default.jsonl"); Default = $true })
    foreach ($vals in (Get-ForcedCombos $choices $nCombos)) {
        $a = @($mechArgs); $parts = @()
        for ($k = 0; $k -lt $choices.Count; $k++) { $a += "--choice=$($choices[$k].key)=$($vals[$k])"; $parts += "$($choices[$k].key)-$($vals[$k])" }
        $name = $parts -join '+'
        if ($name.Length -gt 140) { $name = 'combo_' + ($vals -join '_') }
        $runs.Add([pscustomobject]@{ Phase = $phase; Slug = $slug; Choices = $name; Args = $a; Out = (Join-Path $dir "${slug}__$name.jsonl"); Default = $false })
    }
}
foreach ($ph in $catalog.phases) {
    if ($Phases -notcontains [int]$ph.phase) { continue }
    $m = 0
    foreach ($mech in $ph.mechanics) {
        $m++
        $choices = @($mech.choices)
        $maxCount = if ($choices.Count -gt 0) { ($choices | ForEach-Object { $_.options.Count } | Measure-Object -Maximum).Maximum } else { 0 }
        $n = if ($choices.Count -eq 0) { 0 } else { [Math]::Max(3, [Math]::Min($MaxCombos, $maxCount)) }
        Add-Runs $ph.phase @("--phase=$($ph.phase)", "--mech=$m") ('m{0}_{1}' -f $m, (Get-Slug $mech.name)) $choices $n
    }
    Add-Runs $ph.phase @("--phase=$($ph.phase)") 'phase' @($ph.choices) $PhaseCombos
}
# Main set: every run plays seat $Role. Alternate-seat set: the journals below, same arguments, seat $AltRole.
# Mechanics where the seat decides something: P2 / P3 setup (Limit Cut number swap), P4 _deal (Final Word / Fate alpha / beta);
# P1 has no seat-dependent logic (control: its journals must equal the main ones apart from the header). For P4 the list
# also covers the 12 journals packs\tea\tests\p4_*.toml compare against (they were recorded with seat t1).
$altNames = @{
    1 = @('m3_protean_1__default', 'm5_throttle__default')
    2 = @('m1_limit_cut__default', 'm3_missiles_enumeration__default')
    3 = @('m1_temporal_stasis__default', 'm5_wormhole__default')
    4 = @('m1_final_word__default', 'm3_fate_calibration__default', 'm5_fate_calibration__default',
        'm7_almighty_judgment_1__p4_aj1_order-0',
        'm8_almighty_judgment_2__p4_aj2_order-5',
        'm3_fate_calibration__p4_alpha_ss-1+p4_alpha_def-4+p4_alpha_player-1+p4_alpha_soak-0+p4_alpha_safe-1+p4_alpha_ord1-0+p4_alpha_ord2-1',
        'm5_fate_calibration__combo_1_4_1_0_1_0_1_0_1_0',
        'm1_final_word__p4_fw_light-1+p4_fw_dark-4+p4_fw_player-1+p4_fw_ordained-0',
        'm4_ordained_capital_punishment_1__default', 'm6_ordained_capital_punishment_2__default',
        'm2_optical_sight__p4_opt_order-0+p4_opt_t1-1+p4_opt_t2-2',
        'phase__combo_2_7_0_1_0_3_4_1_5_1_0_1_0_1_6_0_2_1_0_2_0_1_0_1_2_5',
        'm9_temporal_interference_prison__default')
}
foreach ($r in $runs) { $r | Add-Member -NotePropertyName Role -NotePropertyValue $Role -Force; $r | Add-Member -NotePropertyName Index -NotePropertyValue "index_p$($r.Phase).csv" -Force }
if (-not $NoAlt) {
    foreach ($r in @($runs.ToArray())) {
        $leaf = [IO.Path]::GetFileNameWithoutExtension($r.Out)
        if ($altNames.ContainsKey([int]$r.Phase) -and ($altNames[[int]$r.Phase] -contains $leaf)) {
            $dir = Join-Path $outRoot "seat_$AltRole\p$($r.Phase)"
            New-Item -ItemType Directory -Force $dir | Out-Null
            $runs.Add([pscustomobject]@{ Phase = $r.Phase; Slug = $r.Slug; Choices = "$($r.Choices) [seat $AltRole]"; Args = $r.Args;
                Out = (Join-Path $dir "$leaf.jsonl"); Default = $false; Role = $AltRole; Index = "index_seat_${AltRole}_p$($r.Phase).csv" })
        }
    }
}
if (-not $NoVerify) {
    foreach ($r in @($runs | Where-Object Default)) {
        $runs.Add([pscustomobject]@{ Phase = $r.Phase; Slug = $r.Slug; Choices = 'default (verify)'; Args = $r.Args; Role = $r.Role; Index = $r.Index;
            Out = (Join-Path $tmp ("verify_p{0}_{1}.jsonl" -f $r.Phase, $r.Slug)); Default = $false; VerifyOf = $r.Out })
    }
}
Write-Host ("{0} runs, {1} at a time. Logs: {2}" -f $runs.Count, $Parallel, $tmp) -ForegroundColor Cyan

# --- 3. Run ---------------------------------------------------------------------------------------
$queue = New-Object System.Collections.Queue
for ($i = 0; $i -lt $runs.Count; $i++) { $queue.Enqueue($i) }
$active = @{}
$secs = @{}
while ($queue.Count -gt 0 -or $active.Count -gt 0) {
    while ($queue.Count -gt 0 -and $active.Count -lt $Parallel) {
        $i = $queue.Dequeue(); $r = $runs[$i]
        if (Test-Path $r.Out) { Remove-Item $r.Out }
        $argList = @('--headless', '--fixed-fps', '60', '--path', "`"$project`"", '--script', $launcher, '--',
            '--spectate', '--quit-at-end', '--test', '--strat=LPDU', '--seed=1', "--oracle-role=$($r.Role)") + $r.Args + @("`"--oracle-out=$($r.Out)`"")
        $log = Join-Path $tmp ('{0:D4}.log' -f $i); $err = Join-Path $tmp ('{0:D4}.err' -f $i)
        $p = Start-Process -FilePath $Godot -ArgumentList $argList -RedirectStandardOutput $log -RedirectStandardError $err -WindowStyle Hidden -PassThru
        $active[$i] = [pscustomobject]@{ Proc = $p; Start = Get-Date }
    }
    Start-Sleep -Milliseconds 500
    foreach ($i in @($active.Keys)) {
        $a = $active[$i]
        $late = ((Get-Date) - $a.Start).TotalSeconds -gt $TimeoutSec
        if (-not $a.Proc.HasExited -and -not $late) { continue }
        if ($late -and -not $a.Proc.HasExited) { try { $a.Proc.Kill() } catch {} }
        $secs[$i] = [Math]::Round(((Get-Date) - $a.Start).TotalSeconds, 1)
        $active.Remove($i)
        $r = $runs[$i]
        Write-Host ("[{0}/{1}] P{2} {3} {4} ({5} s)" -f ($runs.Count - $queue.Count - $active.Count), $runs.Count, $r.Phase, $r.Slug, $r.Choices, $secs[$i])
    }
}

# --- 4. Index -------------------------------------------------------------------------------------
$hashOf = @{}
foreach ($i in 0..($runs.Count - 1)) { $r = $runs[$i]; if (Test-Path $r.Out) { $hashOf[$r.Out] = (Get-FileHash $r.Out -Algorithm SHA256).Hash } }
foreach ($indexName in ($runs | Where-Object { -not $_.PSObject.Properties['VerifyOf'] } | Select-Object -ExpandProperty Index -Unique)) {
    $rows = @()
    foreach ($i in 0..($runs.Count - 1)) {
        $r = $runs[$i]
        if ($r.Index -ne $indexName -or $r.PSObject.Properties['VerifyOf']) { continue }
        $h = $null; $verdict = 'NO_FILE'; $fails = ''; $listed = ''; $dead = ''; $lines = 0; $choiceText = ''; $nDraws = ''; $nHidden = ''; $nRng = ''
        if (Test-Path $r.Out) {
            $all = Get-Content $r.Out
            $lines = $all.Count
            $h = $all[0] | ConvertFrom-Json
            $v = $all[-1] | ConvertFrom-Json
            $choiceText = (@($h.choices | ForEach-Object { "$($_.key)=$($_.value) ($($_.option))" }) -join ' | ')
            # schema 2: every random draw / config read (header.draws); hidden = roll + roll_shuffle (not menu choices)
            $nDraws = @($h.draws).Count
            $nHidden = @($h.draws | Where-Object { $_.kind -eq 'roll' -or $_.kind -eq 'roll_shuffle' }).Count
            $nRng = $h.rng.global_rng_draws
            if ($v.type -eq 'verdict') {
                $verdict = if ($v.clean) { 'CLEAN' } elseif ($v.ended) { 'FAIL' } else { $v.reason.ToUpper() }
                $fails = $v.fail_count; $listed = $v.fails_listed; $dead = ($v.dead -join ' ')
            }
        }
        $det = ''
        $ver = $runs | Where-Object { $_.PSObject.Properties['VerifyOf'] -and $_.VerifyOf -eq $r.Out }
        if ($ver) { $det = if ($hashOf.ContainsKey($ver.Out) -and $hashOf[$ver.Out] -eq $hashOf[$r.Out]) { 'identical' } else { 'DIFFERENT' } }
        $seat = if ($h) { $h.config.pinned.player_role } else { '' }
        $rows += [pscustomobject]@{ file = (Split-Path $r.Out -Leaf); seat = $seat; verdict = $verdict; fail_count = $fails; fails_listed = $listed;
            dead = $dead; lines = $lines; wall_s = $secs[$i]; determinism = $det; draws = $nDraws; hidden_rolls = $nHidden; rng_draws = $nRng;
            choices = $choiceText; sha256 = $hashOf[$r.Out] }
    }
    $rows | Export-Csv -Path (Join-Path $outRoot $indexName) -NoTypeInformation -Encoding utf8 -Delimiter ';'
    $rows | Format-Table file, verdict, fail_count, wall_s, determinism -AutoSize | Out-String -Width 200 | Write-Host
}
Write-Host "Logs: $tmp"
