# Runs `run --direct` with the configuration (mechanic / start / choices / seed) of an oracle journal header, with extra
# arguments (e.g. --debug trace --debug nisi). Output lines are filtered by -Grep (regex, default FAIL|GUARD|LANE).
# Usage: pwsh tools/run-oracle-config.ps1 -Journal oracle/p2/phase__default.jsonl [-Grep 'TRACE 13[0-9]'] [-Extra '--debug trace']
param([string]$Journal, [string]$Grep = 'FAIL|GUARD|LANE', [string]$Extra = "", [int]$Head = 80)
$root = Split-Path -Parent $PSScriptRoot
$exe = Join-Path $root "target/release/xivsim-cli.exe"
if (-not [System.IO.Path]::IsPathRooted($Journal)) { $Journal = Join-Path $root $Journal }
$h = (Get-Content $Journal -TotalCount 1) | ConvertFrom-Json
$a = @("run", (Join-Path $root "packs/tea"), "--direct", "--seed", "$($h.seed)")
if ($h.mode -eq "phase") { $a += @("--phase", "p2") }
elseif ($h.mechanic) { $a += @("--phase", "p2", "--mech-index", "$($h.mechanic.index)") }
$forced = @{}
foreach ($c in $h.choices) { $forced[$c.key] = $c.value }
if ($h.rolled) { foreach ($p in $h.rolled.PSObject.Properties) { $k = $p.Name -replace "^P2.", ""; if (-not $forced.ContainsKey($k)) { $forced[$k] = $p.Value } } }
foreach ($d in $h.draws) { if ($d.kind -like "roll*" -and $d.key -and -not $forced.ContainsKey($d.key)) { $forced[$d.key] = $d.result } }
foreach ($k in $forced.Keys) { $a += @("--choice", "$k=$($forced[$k])") }
if ($Extra) { $a += $Extra.Split(" ") }
& $exe @a 2>&1 | Select-String -Pattern $Grep | Select-Object -First $Head | ForEach-Object { $_.Line }
