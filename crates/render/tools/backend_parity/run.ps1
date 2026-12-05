# Backend parity check of the VFX renderer: the same effect at the same frozen effect time must give the same image on
# native Vulkan, native DX12 and the browser (WebGPU). Fails (exit 1) when a pair's PSNR is under -MinPsnr dB.
#
# Needs: a release build of the viewer in $Exe; for the web, the wasm package in captures\phase0\fix\web\pkg (see
# docs\tech\render-vfx.md section 7), an HTTP server on the repository root (python -m http.server 8766 --bind 127.0.0.1
# --directory <repo>), node and Playwright (PLAYWRIGHT_DIR = folder whose node_modules holds playwright), ffmpeg.
#
#   powershell -File crates\render\tools\backend_parity\run.ps1 [-Backends vulkan,dx12,web] [-MinPsnr 35]
#
# Output: <Out>\<backend>_<stem>_<t>.png, <Out>\<backend>_<stem>_<t>.log, <Out>\report.tsv (one line per compared pair).
param(
  [string[]]$Backends = @("vulkan", "dx12", "web"),
  # 02/12 lot 3: lowest pair measured 42.5 dB (m0361, Lines); the two phase-0 defects measured 14.8 dB (DX12 drawn
  # before the stage pipelines) and 13.0 dB (web capture with another camera)
  [double]$MinPsnr = 35.0,
  [string]$Out = "captures\phase0\fix\parity",
  [string]$Exe = "target-vfx\release\xivsim.exe",
  [string]$Size = "960x540",
  [double]$ExitAfter = 14
)
# Continue: the viewer logs to stderr, which Windows PowerShell 5 turns into error records
$ErrorActionPreference = "Continue"
$root = (Resolve-Path "$PSScriptRoot\..\..\..\..").Path
Set-Location $root
New-Item -ItemType Directory -Force $Out | Out-Null
$inv = [cultureinfo]::InvariantCulture
# the 4 spike effects, at frozen effect times (seconds) chosen where every effect draws a lot
$cases = @(
  @{ stem = "m0354sp01c0c"; path = "vfx/monster/m0354/eff/m0354sp01c0c.avfx"; times = @((1 / 30), (13 / 30)) },
  @{ stem = "m0361sp_16c0t"; path = "vfx/monster/m0361/eff/m0361sp_16c0t.avfx"; times = @((6 / 30)) },
  @{ stem = "d2az_b0_g03t0c"; path = "vfx/monster/gimmick3/eff/d2az_b0_g03t0c.avfx"; times = @((22 / 30)) },
  @{ stem = "d2ac2_b4_g12c0c"; path = "vfx/monster/gimmick2/eff/d2ac2_b4_g12c0c.avfx"; times = @(1.0, 3.0) }
)
$w, $h = $Size.Split("x")
$jobs = @()
$shots = @()
foreach ($c in $cases) {
  foreach ($t in $c.times) {
    $ts = $t.ToString("0.0000", $inv)
    $key = "$($c.stem)_$ts"
    $shots += $key
    foreach ($b in $Backends) {
      $png = "$Out\${b}_$key.png"
      $log = "$Out\${b}_$key.log"
      if ($b -eq "web") {
        # identical options, read by the page from its URL (main.rs RunConfig::from_args)
        $jobs += @{ query = "vfx=$($c.path)&pack=/packs/tea&fixed-fps=30&freeze-at=$ts&dump-packets"; out = $png; log = $log; w = [int]$w; h = [int]$h }
      } else {
        $env:WGPU_BACKEND = $b
        & $Exe --vfx $c.path --fixed-fps 30 --freeze-at $ts --size $Size --shot "${ts}:$png" --exit-after $ExitAfter --dump-packets *> $log
        Remove-Item Env:\WGPU_BACKEND
        if (-not (Test-Path $png)) { Write-Host "MISSING $png (see $log)"; }
      }
    }
  }
}
if ($jobs.Count -gt 0) {
  ConvertTo-Json -InputObject $jobs -Depth 4 | Set-Content "$Out\web_jobs.json"
  node "$PSScriptRoot\web_capture.mjs" "$Out\web_jobs.json"
}

# packet checksum of the frozen frame (the CPU side: same draw list on every target?)
function Get-PacketHash([string]$log) {
  if (-not (Test-Path $log)) { return "-" }
  $m = Select-String -Path $log -Pattern "XIVSIM_PACKET draws=(\d+) vertices=(\d+) hash=([0-9a-f]+)" | Select-Object -Last 1
  if ($m) { return "$($m.Matches[0].Groups[1].Value)/$($m.Matches[0].Groups[2].Value)/$($m.Matches[0].Groups[3].Value)" }
  return "-"
}

$fail = 0
$lines = @("case`ta`tb`tpsnr_avg_db`tpacket_a`tpacket_b`tverdict")
foreach ($k in $shots) {
  for ($i = 0; $i -lt $Backends.Count; $i++) {
    for ($j = $i + 1; $j -lt $Backends.Count; $j++) {
      $a = $Backends[$i]; $b = $Backends[$j]
      $pa = "$Out\${a}_$k.png"; $pb = "$Out\${b}_$k.png"
      if (-not ((Test-Path $pa) -and (Test-Path $pb))) {
        $lines += "$k`t$a`t$b`t-`t-`t-`tMISSING"; $fail++; continue
      }
      $txt = & ffmpeg -hide_banner -i $pa -i $pb -lavfi "[0:v]format=rgb24[x];[1:v]format=rgb24[y];[x][y]psnr" -f null - 2>&1 | Out-String
      $m = [regex]::Match($txt, "average:(inf|[0-9.]+)")
      $psnr = if ($m.Success) { $m.Groups[1].Value } else { "?" }
      $ok = ($psnr -eq "inf") -or (($psnr -ne "?") -and ([double]::Parse($psnr, $inv) -ge $MinPsnr))
      if (-not $ok) { $fail++ }
      $lines += "$k`t$a`t$b`t$psnr`t$(Get-PacketHash "$Out\${a}_$k.log")`t$(Get-PacketHash "$Out\${b}_$k.log")`t$(if ($ok) { 'ok' } else { 'FAIL' })"
    }
  }
}
$lines | Set-Content "$Out\report.tsv"
$lines | ForEach-Object { Write-Host $_ }
if ($fail -gt 0) { Write-Host "BACKEND PARITY: $fail pair(s) under $MinPsnr dB or missing"; exit 1 }
Write-Host "BACKEND PARITY: ok (every pair >= $MinPsnr dB)"
exit 0
