# Replays the whole UI recette (docs/tech/ui-recette.md). Build first:
#   (from the repository root) $env:CARGO_TARGET_DIR='target-ui'; cargo build --manifest-path crates\app\Cargo.toml
# Settings go to a scratch %APPDATA% so the user's file is untouched; logs and shots land in target-ui\.
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..\..\..')).Path   # repository root, from this script's place
$exe  = "$root\target-ui\debug\xivsim.exe"
$s    = 'crates\app\tests\ui-scripts\'
function Reset-Settings { Remove-Item -Recurse -Force "$root\target-ui\appdata" -ErrorAction SilentlyContinue; New-Item -ItemType Directory -Force "$root\target-ui\appdata" | Out-Null }
function Run-Ui([string]$name, [string]$list) {
    $env:APPDATA = "$root\target-ui\appdata"
    $env:XIVSIM_CONFIG_FILE = "$env:APPDATA\settings.json"
    $sw = [Diagnostics.Stopwatch]::StartNew()
    Start-Process -WorkingDirectory $root -FilePath $exe -ArgumentList $list.Split(' ') -Wait `
        -RedirectStandardOutput "$root\target-ui\$name.out" -RedirectStandardError "$root\target-ui\$name.err"
    $bad = Select-String -Path "$root\target-ui\$name.out","$root\target-ui\$name.err" -Pattern 'panicked|XIVSIM_GAME_ERROR' -ErrorAction SilentlyContinue
    '{0,-8} {1,5:N1}s  panics/errors: {2}' -f $name, $sw.Elapsed.TotalSeconds, @($bad).Count
}
Reset-Settings
Run-Ui p1  "--input-script ${s}01-home.txt,${s}01-fight.txt"
Run-Ui p2  "--phase 1 --input-script ${s}02-seat.txt"
Reset-Settings
Run-Ui p3  "--phase 1 --size 1600x900 --input-script ${s}03-menu.txt,${s}03-home.txt"
Run-Ui p3q "--phase 1 --exit-after 60 --input-script ${s}03-quit.txt"
Reset-Settings
Run-Ui p4  "--phase 1 --input-script ${s}04-party.txt"
Run-Ui p4b "--phase 1 --input-script ${s}04-relaunch.txt"
Reset-Settings
Run-Ui p5  "--phase 2 --start chakrams --speed 3 --input-script ${s}05-enmity.txt"
Reset-Settings
Run-Ui p6  "--phase 1 --input-script ${s}06-hide.txt"
Reset-Settings
Run-Ui p7  "--input-script ${s}07-mp.txt,${s}07-host.txt,${s}07-back.txt"
# selectors: arrows step, the value opens the list (home board, gallery with a 40-choice list), video settings + zoom out in a fight
Reset-Settings
Run-Ui p14  "--input-script ${s}14-selectors.txt"
Run-Ui p14b "--ui-gallery --input-script ${s}14-gallery-list.txt"
Reset-Settings
Run-Ui p15  "--phase 1 --size 1280x720 --input-script ${s}15-video.txt"
Select-String -Path "$root\target-ui\p*.out","$root\target-ui\p*.err" -Pattern 'XIVSIM_INPUT' | ForEach-Object { ($_.Line -replace '\x1b\[[0-9;]*m','') -replace '^.*XIVSIM_INPUT','XIVSIM_INPUT' }
