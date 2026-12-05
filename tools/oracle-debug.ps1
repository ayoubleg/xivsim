# Replays one oracle journal with script debug tags and prints the script lines matching -Grep (regex) and the fails.
# Usage: pwsh tools/oracle-debug.ps1 -Journal oracle/p2/x.jsonl [-Tags plan,trace] [-Grep 'PLAN 13[0-9]|TRACE 13'] [-Head 60]
param([string]$Journal, [string]$Tags = "plan", [string]$Grep = "PLAN", [int]$Head = 60, [string]$Out = "")
$root = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($Journal)) { $Journal = Join-Path $root $Journal }
if (-not $Out) { $Out = Join-Path $env:TEMP "oracle-debug.jsonl" }
$env:XIVSIM_DEBUG = $Tags
& (Join-Path $root "target/release/xivsim-cli.exe") journal oracle $Journal --pack (Join-Path $root "packs/tea") --journal $Out 2>&1 |
    Where-Object { $_ -match '^\[SCRIPT\]' } | Where-Object { $_ -match $Grep } | Select-Object -First $Head |
    ForEach-Object { ($_ -replace '^\[SCRIPT\] DEBUG tea:[^ ]* ', '') -replace '\(evals[^)]*\)', '' }
Remove-Item Env:\XIVSIM_DEBUG
Select-String -Path $Out -Pattern '"ev":"fail"' | ForEach-Object { $j = $_.Line | ConvertFrom-Json; "FAIL t=$($j.t) $($j.text)" } | Select-Object -Unique -First 6
