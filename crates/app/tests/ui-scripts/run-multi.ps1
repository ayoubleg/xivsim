# Parcours 8 of the UI recette (docs/tech/ui-recette.md): two windows through the relay, from the home boards to the
# host leaving. Build first:
#   (from the repository root)
#   $env:CARGO_TARGET_DIR='target-net'; cargo build -p xivsim-server
#   $env:CARGO_TARGET_DIR='target-ui';  cargo build --manifest-path crates\app\Cargo.toml
# Logs: target-ui\ma.out/.err (host A), target-ui\mb.out/.err (guest B), target-ui\mserver.out/.err; shots in captures\multi\.
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..\..')).Path   # repository root, from this script's place
$exe  = "$root\target-ui\debug\xivsim.exe"
$s    = 'crates\app\tests\ui-scripts\'
if (Get-NetTCPConnection -LocalPort 8787 -State Listen -ErrorAction SilentlyContinue) { throw 'port 8787 is already in use' }
Remove-Item -Recurse -Force "$root\target-ui\appdata" -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$root\target-ui\appdata" | Out-Null
$env:APPDATA = "$root\target-ui\appdata"
$env:XIVSIM_CONFIG_FILE = "$env:APPDATA\settings.json"
Remove-Item "$root\target-ui\session.code" -ErrorAction SilentlyContinue
$server = Start-Process -WorkingDirectory $root -FilePath "$root\target-net\debug\xivsim-server.exe" -PassThru -WindowStyle Hidden `
    -RedirectStandardOutput "$root\target-ui\mserver.out" -RedirectStandardError "$root\target-ui\mserver.err"
Start-Sleep 1
function Start-Window([string]$name, [string]$list) {
    Start-Process -WorkingDirectory $root -FilePath $exe -ArgumentList $list.Split(' ') `
        -RedirectStandardOutput "$root\target-ui\$name.out" -RedirectStandardError "$root\target-ui\$name.err" | Out-Null
}
Start-Window ma "--session-code-file target-ui/session.code --input-script ${s}08-a-home.txt,${s}08-a-fight.txt"
# B starts once A's fight window has written the session code
$t = [Diagnostics.Stopwatch]::StartNew()
while (-not (Test-Path "$root\target-ui\session.code") -and $t.Elapsed.TotalSeconds -lt 60) { Start-Sleep -Milliseconds 200 }
Start-Sleep -Milliseconds 500
Start-Window mb "--input-script ${s}08-b-home.txt,${s}08-b-fight.txt,${s}08-b-after.txt"
# wait for every window of the journey (they are chained processes), at most 150 s
function Get-Windows { Get-CimInstance Win32_Process -Filter "Name='xivsim.exe'" | Where-Object { $_.ExecutablePath -like "$root\target-ui\*" } }
$t.Restart()
Start-Sleep 5
while (@(Get-Windows).Count -gt 0 -and $t.Elapsed.TotalSeconds -lt 150) { Start-Sleep -Milliseconds 500 }
foreach ($w in @(Get-Windows)) { Stop-Process -Id $w.ProcessId -Force; 'killed a window left behind: ' + $w.ProcessId }
Stop-Process -Id $server.Id -Force -ErrorAction SilentlyContinue
$clean = { param($f) Get-Content $f -ErrorAction SilentlyContinue | ForEach-Object { ($_ -replace '\x1b\[[0-9;]*m','') } }
foreach ($n in 'ma','mb') {
    "---- $n"
    $lines = & $clean "$root\target-ui\$n.out"; $lines += & $clean "$root\target-ui\$n.err"
    $lines | Where-Object { $_ -match 'XIVSIM_(NET|INPUT|SCRIPT|GAME run|HOME)|panicked|XIVSIM_GAME_ERROR' } | ForEach-Object { $_ -replace '^.*(XIVSIM_)','$1' }
}
