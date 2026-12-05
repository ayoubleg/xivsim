# Sweeps the Limit Cut mechanic of P2 (strat lpdu, 8 bots) over random draws of the number order (_p2_lc_numbers_7.._1, a
# Fisher-Yates shuffle: _k in 0..k), the Hawk Blaster axis (0..3) and the human number (0..7). Prints only the failures
# (the draw and the end of the output) and the total.
# Usage: pwsh tools/sweep-lc.ps1 [-Count 400] [-Seed 15] [-Jobs 8] [-Phase p2] [-Mech limit_cut]
param([int]$Count = 400, [int]$Seed = 15, [int]$Jobs = 8, [string]$Phase = "p2", [string]$Mech = "limit_cut", [string]$Strat = "lpdu")
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target/release/xivsim-cli.exe"
$pack = Join-Path $root "packs/tea"
$rng = [System.Random]::new($Seed)
$draws = 1..$Count | ForEach-Object {
    $c = @()
    foreach ($k in 7..1) { $c += "--choice"; $c += "_p2_lc_numbers_$k=$($rng.Next(0, $k + 1))" }
    $c += "--choice"; $c += "p2_blaster_axis=$($rng.Next(0, 4))"
    $c += "--choice"; $c += "p2_lc_player=$($rng.Next(0, 8))"
    , $c
}
$results = $draws | ForEach-Object -ThrottleLimit $Jobs -Parallel {
    $c = $_
    $out = & $using:exe run $using:pack --phase $using:Phase --mech $using:Mech --strat $using:Strat --direct --quiet @c 2>&1 | Out-String
    $ok = ($LASTEXITCODE -eq 0) -and ($out -match "result: clean")
    [pscustomobject]@{ ok = $ok; draw = ($c -join " "); tail = (($out -split "`n" | Select-Object -Last 4) -join " | ") }
}
$fails = @($results | Where-Object { -not $_.ok })
foreach ($f in $fails) { "FAIL $($f.draw)`n   $($f.tail)" }
"sweep: $($results.Count) draws, $($fails.Count) fail(s)"
if ($fails.Count -gt 0) { exit 1 }
