# Positions of some roles from a journal written by `journal oracle --journal` / `run --journal`, between two times.
# Usage: pwsh tools/journal-pos.ps1 -Journal x.jsonl -From 130 -To 132 -Roles m1,m2 [-Every 5]
param([string]$Journal, [double]$From, [double]$To, [string]$Roles = "", [int]$Every = 5)
$want = if ($Roles) { $Roles.Split(",") } else { @() }
$n = 0
foreach ($line in [System.IO.File]::ReadLines($Journal)) {
    if (-not $line.StartsWith('{"type":"tick"')) { continue }
    $t = [double]([regex]::Match($line, '"t":([0-9.]+)').Groups[1].Value)
    if ($t -lt $From -or $t -gt $To) { continue }
    $n++; if ($n % $Every -ne 1 -and $Every -gt 1) { continue }
    $o = $line | ConvertFrom-Json
    $s = "t=$t"
    foreach ($e in $o.ents) { if ($want.Count -eq 0 -or $want -contains $e.id) { $s += " $($e.id)($($e.x),$($e.z))$(if (-not $e.alive) {'X'})" } }
    $s
}
