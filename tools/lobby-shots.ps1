<#
.SYNOPSIS
  Still pictures of the lobby scenes for the site (docs/tech/pack-format.md section 8).

.DESCRIPTION
  For every pack that has a `lobby.toml`, renders the scene with no interface (`xivsim --lobby-shot`) in 3840x2160 (`-Size`) in the
  four combinations { full pack, public pack (no game files) } x { whole room, arena only } and writes
  site/data/lobby/<pack>-<full|public>-<room|arena>.jpg. The folder is ignored by git: the full-pack pictures show the
  game's files.

  The public pack is a copy of the pack folder (and of its base) without `game/` and `players/`, in a temporary folder
  that is removed at the end. Every run of the app gets its own temporary APPDATA (the user's settings are never read or
  written), and a run that does not finish in time is stopped by its PID.

.PARAMETER Exe
  The xivsim executable (default: a release build when there is one, else the debug build of target-t2).

.PARAMETER Pack
  Only these pack ids (default: every pack with a lobby.toml).

.PARAMETER TimeoutS
  Seconds a run may last before it is stopped (default 180: the first frames compile the pipelines).
#>
param(
    [string]$Exe = "",
    [string[]]$Pack = @(),
    [int]$TimeoutS = 180,
    [string]$Size = "3840x2160"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
if (-not $Exe) {
    $Exe = @("target\release\xivsim.exe", "target-app\release\xivsim.exe", "target-t2\debug\xivsim.exe") |
        ForEach-Object { Join-Path $root $_ } | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if (-not $Exe -or -not (Test-Path $Exe)) { throw "no xivsim executable found: build it or pass -Exe" }

$out = Join-Path $root "site\data\lobby"
New-Item -ItemType Directory -Force $out | Out-Null
$work = Join-Path $env:TEMP ("xs-lobby-shots-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Force $work | Out-Null

$packs = Get-ChildItem (Join-Path $root "packs") -Directory |
    Where-Object { Test-Path (Join-Path $_.FullName "lobby.toml") } |
    ForEach-Object { $_.Name } | Where-Object { $Pack.Count -eq 0 -or $Pack -contains $_ }
if (-not $packs) { throw "no pack with a lobby.toml" }

# a folder of the pack (and of its base) without the game's files
function New-PublicCopy([string]$id) {
    $dest = Join-Path $work "public\packs"
    New-Item -ItemType Directory -Force $dest | Out-Null
    foreach ($name in @($id, "common")) {
        $src = Join-Path $root "packs\$name"
        if (-not (Test-Path $src)) { continue }
        & robocopy $src (Join-Path $dest $name) /E /XD game players extracted bundles /XF manifest.json /NFL /NDL /NJH /NJS /NP | Out-Null
        if ($LASTEXITCODE -ge 8) { throw "robocopy failed for $name ($LASTEXITCODE)" }
    }
    $global:LASTEXITCODE = 0
    return (Join-Path $dest $id)
}

function Invoke-Shot([string]$packDir, [string]$decor, [string]$file) {
    $tmp = Join-Path $work ("run-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
    New-Item -ItemType Directory -Force $tmp | Out-Null
    $env:APPDATA = $tmp
    $env:LOCALAPPDATA = $tmp
    $png = Join-Path $tmp "shot.jpg"
    $a = @("--lobby-shot", $png, "--size", $Size, "--no-ui-save", "--pack", $packDir, "--decor", $decor)
    $p = Start-Process -FilePath $Exe -ArgumentList $a -WorkingDirectory $root -PassThru -WindowStyle Minimized `
        -RedirectStandardError (Join-Path $tmp "err.log") -RedirectStandardOutput (Join-Path $tmp "out.log")
    try {
        if (-not $p.WaitForExit($TimeoutS * 1000)) {
            Stop-Process -Id $p.Id -Force
            throw "timeout after $TimeoutS s (stopped PID $($p.Id))"
        }
        if (-not (Test-Path $png)) { throw "no picture written (exit $($p.ExitCode)); see $tmp\err.log" }
        Move-Item -Force $png $file
    } finally {
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
    }
}

$oldAppData = $env:APPDATA
$oldLocal = $env:LOCALAPPDATA
try {
    foreach ($id in $packs) {
        $public = New-PublicCopy $id
        foreach ($variant in @("full", "public")) {
            $dir = if ($variant -eq "full") { "packs/$id" } else { $public }
            foreach ($decor in @(@("room", "full"), @("arena", "arena"))) {
                $file = Join-Path $out "$id-$variant-$($decor[0]).jpg"
                Write-Host "$id $variant $($decor[0]) -> $file"
                Invoke-Shot $dir $decor[1] $file
            }
        }
    }
} finally {
    $env:APPDATA = $oldAppData
    $env:LOCALAPPDATA = $oldLocal
    Remove-Item -Recurse -Force $work -ErrorAction SilentlyContinue
}
Write-Host "done: $out"
