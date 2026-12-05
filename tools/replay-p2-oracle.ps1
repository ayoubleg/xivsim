# Replays every oracle P2 journal (oracle/p2) with `journal oracle --journal` and prints only the failing ones
# (fails of the strat; Spin Crusher / Plasma Shield fails are expected; in a journal whose OT dies of the chosen Spin Crusher only the
# contact / tornado fails are listed, the rest is the chain of that death: no Ice, no Earth Missile bait).
# Usage: pwsh tools/replay-p2-oracle.ps1 [-Filter m5] [-Quiet]
param([string]$Filter = "", [string]$Dir = "", [string]$Pack = "")
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target/release/xivsim-cli.exe"
if (-not $Dir) { $Dir = Join-Path $root "oracle/p2" }
if (-not $Pack) { $Pack = Join-Path $root "packs/tea" }
$tmp = Join-Path $env:TEMP "replay-p2-oracle.jsonl"
$expected = 'Spin Crusher|Plasma Shield'
$total = 0; $bad = 0
foreach ($f in Get-ChildItem $Dir -Filter *.jsonl | Where-Object { $_.Name -like "*$Filter*" }) {
    $total++
    & $exe journal oracle $f.FullName --pack $Pack --journal $tmp *> $null
    $deadExpected = (Select-String -Path $f.FullName -Pattern 'Spin Crusher' -Quiet)
    $fails = @(Select-String -Path $tmp -Pattern '"ev":"fail"|"ev":"script_error"' | ForEach-Object { $_.Line } |
        Where-Object { $_ -notmatch $expected -and (-not $deadExpected -or $_ -match 'touched with different Nisi|Liquid Rage|walked into|SCRIPT ERROR') } | ForEach-Object { $_ | ConvertFrom-Json } | ForEach-Object { if ($_.ev -eq "script_error") { $_ | Add-Member -NotePropertyName text -NotePropertyValue ("SCRIPT ERROR " + $_.message) -Force }; $_ } | Sort-Object f)
    if ($fails.Count -gt 0) {
        $bad++
        $first = $fails[0]
        "FAIL $($f.Name -replace '\.jsonl$','')  n=$($fails.Count)  first t=$($first.t) $($first.text)"
    }
}
"TOTAL $total journals, $bad failing"
