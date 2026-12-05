# R15 (Limit Cut, P2) numeric check on a journal written by `run --journal`.
# - at the snapshot of each Alpha Sword (aid 18484): angle between the odd bot's facing and (a) the clockwise tangent of
#   the arena at its position, (b) the heading of its walk over the last 0.1 s (if it is moving);
# - at each Super Blassty Charge (aid 19279): anti-knockback status (1209 Arm's Length / 160 Surecast) on the even, the
#   even's facing vs CC, and any other living player inside the line (55 x 10) from CC to the even.
# Usage: pwsh tools/r15-check.ps1 -Journal x.jsonl [-Quiet]   (exit 1 if a Blassty line touches someone or the anti-KB is missing)
param([string]$Journal, [switch]$Quiet)
$ticks = @{}
$effects = @()
foreach ($line in [System.IO.File]::ReadLines($Journal)) {
    if ($line.StartsWith('{"type":"tick"')) {
        $f = [int][regex]::Match($line, '"f":(\d+)').Groups[1].Value
        $ticks[$f] = $line
    } elseif ($line.Contains('"ev":"action_effect"') -and ($line.Contains('"aid":18484') -or $line.Contains('"aid":19279'))) {
        $effects += $line
    }
}
function Get-Ents($f) {
    $o = $ticks[$f] | ConvertFrom-Json
    $h = @{}
    foreach ($e in $o.ents) { $h[$e.id] = $e }
    $h
}
function Get-Bearing($dx, $dz) { ([math]::Atan2($dx, -$dz) * 180 / [math]::PI + 360) % 360 }
function Get-AngDiff($a, $b) { $d = (($a - $b) % 360 + 540) % 360 - 180; [math]::Abs($d) }
$bad = 0
foreach ($line in $effects) {
    $e = $line | ConvertFrom-Json
    $f = [int]$e.f
    while (-not $ticks.ContainsKey($f) -and $f -gt 0) { $f-- }
    $now = Get-Ents $f
    $role = $e.targets[0]
    $me = $now[$role]
    if ($e.aid -eq 18484) {
        $b = Get-Bearing ($me.x - 100) ($me.z - 100)
        $tan = ($b + 90) % 360
        $dTan = Get-AngDiff $me.face $tan
        $p = Get-Ents ([math]::Max(0, $f - 6))
        $mv = [math]::Sqrt(($me.x - $p[$role].x) * ($me.x - $p[$role].x) + ($me.z - $p[$role].z) * ($me.z - $p[$role].z))
        $dRun = if ($mv -gt 0.05) { [math]::Round((Get-AngDiff $me.face (Get-Bearing ($me.x - $p[$role].x) ($me.z - $p[$role].z))), 1) } else { "still" }
        "ALPHA t=$($e.t) odd=$role face=$([math]::Round($me.face,1)) tangent=$([math]::Round($tan,1)) d_tangent=$([math]::Round($dTan,1)) d_run=$dRun moved=$([math]::Round($mv,2))"
    } else {
        $cc = $now[$e.src]
        $kb = @($me.st | Where-Object { $_.sid -eq 1209 -or $_.sid -eq 160 }).Count -gt 0
        $out = @()
        if ($cc) {
            $bear = Get-Bearing ($me.x - $cc.x) ($me.z - $cc.z)
            $r = $bear * [math]::PI / 180
            foreach ($k in $now.Keys) {
                if ($k -eq $role -or -not $now[$k].alive -or -not ($now[$k].st -is [array] -or $now[$k].st -eq $null -or $true)) { continue }
                if ($k -notmatch '^(t1|t2|h1|h2|m1|m2|r1|r2)$') { continue }
                $dx = $now[$k].x - $cc.x; $dz = $now[$k].z - $cc.z
                $along = $dx * [math]::Sin($r) + (-$dz) * [math]::Cos($r)
                $side = $dx * [math]::Cos($r) + $dz * [math]::Sin($r)
                if ($along -ge 0 -and $along -le 55 -and [math]::Abs($side) -le 5) { $out += $k }
            }
            $fc = Get-AngDiff $me.face (Get-Bearing ($cc.x - $me.x) ($cc.z - $me.z))
        } else { $fc = "no-cc" }
        $dist = if ($cc) { [math]::Round([math]::Sqrt([math]::Pow($me.x - $cc.x, 2) + [math]::Pow($me.z - $cc.z, 2)), 1) } else { "?" }
        # out_deg: angle of the line from the anticlockwise tangent at CC, positive = towards the outside of the arena
        $outDeg = if ($cc) { $tb = (Get-Bearing ($cc.x - 100) ($cc.z - 100)) - 90; [math]::Round(((($bear - $tb) % 360) + 540) % 360 - 180, 1) } else { "?" }
        "BLASSTY t=$($e.t) even=$role antiKB=$kb face_vs_cc=$([math]::Round([double]$fc,1)) dist_cc=$dist out_deg=$outDeg in_line=[$($out -join ',')]"
        if (-not $kb -or $out.Count -gt 0) { $bad++ }
    }
}
if ($bad -gt 0) { "R15 check: $bad bad Blassty"; exit 1 } else { "R15 check: ok" }
