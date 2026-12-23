# Parcours 6 (F6 / F7), 9 (paste), 11 (settings in the menu), 12 (J hint), 13 (strip in P2) of the UI recette.
# Settings go to a scratch %APPDATA%. Logs: target-ui\p6.out, p9.out, p11.out ... ; shots in captures\ui\.
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..\..')).Path   # repository root, from this script's place
$exe  = "$root\target-ui\debug\xivsim.exe"
$s    = 'crates\app\tests\ui-scripts\'
function Reset-Settings { Remove-Item -Recurse -Force "$root\target-ui\appdata" -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$root\target-ui\appdata" | Out-Null }
function Run-Ui([string]$name, [string]$list) {
    $env:APPDATA = "$root\target-ui\appdata"
    $env:XIVSIM_CONFIG_FILE = "$env:APPDATA\settings.json"
    Start-Process -WorkingDirectory $root -FilePath $exe -ArgumentList $list.Split(' ') -Wait `
        -RedirectStandardOutput "$root\target-ui\$name.out" -RedirectStandardError "$root\target-ui\$name.err"
    $bad = Select-String -Path "$root\target-ui\$name.out","$root\target-ui\$name.err" -Pattern 'panicked|XIVSIM_GAME_ERROR' -ErrorAction SilentlyContinue
    '{0,-5} panics/errors: {1}' -f $name, @($bad).Count
}
Reset-Settings
Run-Ui p6  "--phase 1 --input-script ${s}06-hide.txt"
Set-Clipboard 'Pasted Nick'
Run-Ui p9  "--input-script ${s}09-paste.txt,${s}07-host.txt,${s}09-back.txt"
Reset-Settings
Run-Ui p11 "--phase 1 --input-script ${s}11-settings.txt"
Run-Ui p12 "--phase 1 --input-script ${s}12-jhint.txt"
Run-Ui p13 "--phase 2 --input-script ${s}13-strip-p2.txt"
Select-String -Path "$root\target-ui\p6.out","$root\target-ui\p6.err","$root\target-ui\p9.out","$root\target-ui\p9.err","$root\target-ui\p11.out","$root\target-ui\p11.err","$root\target-ui\p12.out","$root\target-ui\p12.err" -Pattern 'XIVSIM_INPUT|XIVSIM_HOME session|XIVSIM_GAME run config' | ForEach-Object { ($_.Line -replace '\x1b\[[0-9;]*m','') -replace '^.*XIVSIM_','XIVSIM_' }
