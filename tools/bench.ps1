# Native bench of the fight (docs/tech/perf.md): spectator, 8 bots, one JSON file per run in target-bench\results.
#   tools\bench.ps1 -Exe <xivsim.exe> -Tag plain -Phases 1,2,3,4 -Themes ffxiv,strike -Sizes 1920x1080,3840x2160 `
#       -Qualities 2 -Decors full -Passes 3 [-ExtArgs '--opt','value'] [-Secs 20] [-Warm 5]
# Bench mode is `--bench-out` (crates/app/src/game/bench.rs); `--no-ui-save` = default settings (vsync off, no FPS limit).
param(
    [Parameter(Mandatory)][string]$Exe,
    [string]$Tag = 'plain',
    [int[]]$Phases = @(1, 2, 3, 4),
    [string[]]$Themes = @('ffxiv'),
    [string[]]$Sizes = @('1920x1080'),
    [int[]]$Qualities = @(2),
    [string[]]$Decors = @('full'),
    [int]$Passes = 3,
    # extra command-line arguments passed as they are to the app (options of an optional extension build)
    [string[]]$ExtArgs = @(),
    [int]$Secs = 20,
    [int]$Warm = 5,
    [string]$Out = ''
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $Out) { $Out = Join-Path $root 'target-bench\results' }
New-Item -ItemType Directory -Force $Out | Out-Null
foreach ($pass in 1..$Passes) { foreach ($p in $Phases) { foreach ($t in $Themes) { foreach ($s in $Sizes) { foreach ($q in $Qualities) { foreach ($d in $Decors) {
    $id = "$Tag-p$p-$t-$s-q$q-$d-pass$pass"
    $file = Join-Path $Out "$id.json"
    if (Test-Path $file) { continue }
    $a = @('--pack', "$root\packs\tea", '--phase', "$p", '--seat', 'spectate', '--no-ui-save', '--ui-theme', $t, '--ui-quality', "$q",
           '--decor', $d, '--size', $s, '--bench-out', $file, '--bench-secs', "$Secs", '--bench-warm', "$Warm", '--strat', 'lpdu')
    $a += $ExtArgs
    $log = Join-Path $Out "$id.log"
    # Start-Process joins the arguments with spaces: the ones with a space (paths) need their quotes
    $a = $a | ForEach-Object { if ($_ -match ' ') { '"' + $_ + '"' } else { $_ } }
    $pr = Start-Process -FilePath $Exe -ArgumentList $a -WorkingDirectory $root -PassThru -RedirectStandardOutput $log -RedirectStandardError "$log.err" -WindowStyle Minimized
    if (-not $pr.WaitForExit(($Secs + $Warm + 150) * 1000)) { $pr.Kill(); "TIMEOUT $id" }
    if (Test-Path $file) { "ok $id" } else { "NO RESULT $id" }
}}}}}}
