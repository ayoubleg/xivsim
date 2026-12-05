# Runs every start point of every phase of the pack (`run --phase <p> --start <key> --direct`, bots) and prints only the
# ones that are not clean. Usage: pwsh tools/sweep-starts.ps1 [-Phase p2] [-Exe path/to/xivsim-cli.exe]
param([string]$Phase = "", [string]$Pack = "", [string]$Exe = "")
$root = Split-Path -Parent $PSScriptRoot
if (-not $Pack) { $Pack = Join-Path $root "packs/tea" }
if (-not $Exe) { $Exe = Join-Path $root "target/release/xivsim-cli.exe" }
$total = 0; $bad = 0
foreach ($dir in Get-ChildItem (Join-Path $Pack "phases") -Directory | Where-Object { -not $Phase -or $_.Name -eq $Phase }) {
    $tl = Join-Path $dir.FullName "timeline.toml"
    if (-not (Test-Path $tl)) { continue }
    $lines = Get-Content $tl
    $starts = @()
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match '^\[\[start\]\]') {
            for ($j = $i + 1; $j -lt $lines.Count -and $lines[$j] -notmatch '^\['; $j++) {
                if ($lines[$j] -match '^\s*key\s*=\s*"([^"]+)"') { $starts += $Matches[1]; break }
            }
        }
    }
    foreach ($s in $starts) {
        $total++
        $out = & $Exe run $Pack --phase $dir.Name --start $s --direct 2>&1
        $res = ($out | Select-String '^\[SIM\] result:' | Select-Object -Last 1)
        if (-not $res -or $res.Line -notmatch 'result: clean') {
            $bad++
            "FAIL $($dir.Name)/$s  $($res.Line)"
            $out | Select-String 'FAIL|ERROR' | Select-Object -First 2 | ForEach-Object { "    $($_.Line)" }
        }
    }
}
"TOTAL $total start points, $bad not clean"
