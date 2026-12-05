# Builds and runs the curve oracle (see main.cpp). Needs MSVC (VS 2022) and the Waju-Sims checkout.
# Compiler flags follow the native extension's exactness contract (native/xiv_vfx_native/CMakeLists.txt, core.hpp):
# /fp:precise, no FMA contraction (curve.cpp has #pragma fp_contract(off)), no /arch:AVX2.
# Output: crates/xvfx/tests/data/curve_oracle.txt
param(
    [string]$WajuSims = '',   # default: WAJU_DIR (environment or .env)
    [string]$Vcvars = 'C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat'
)
. (Join-Path $PSScriptRoot '..\..\..\..\tools\env.ps1')
if (-not $WajuSims) { $WajuSims = Get-XivsimVar 'WAJU_DIR' 'Waju-Sims checkout' }
$ErrorActionPreference = 'Stop'
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = (Resolve-Path (Join-Path $here '..\..\..\..')).Path
$src = Join-Path $WajuSims 'native\xiv_vfx_native\src'
$work = Join-Path $repo 'target-vfx\curve_oracle'
New-Item -ItemType Directory -Force $work | Out-Null
$exe = Join-Path $work 'curve_oracle.exe'
$cmd = "call `"$Vcvars`" >nul && cl /nologo /std:c++20 /O2 /fp:precise /EHsc /I`"$src`" `"$here\main.cpp`" `"$src\curve.cpp`" /Fo`"$work\\`" /Fe`"$exe`""
cmd /c $cmd
if ($LASTEXITCODE -ne 0) { throw "cl failed ($LASTEXITCODE)" }
$out = Join-Path $repo 'crates\xvfx\tests\data\curve_oracle.txt'
New-Item -ItemType Directory -Force (Split-Path $out) | Out-Null
& $exe $out
if ($LASTEXITCODE -ne 0) { throw "curve_oracle failed ($LASTEXITCODE)" }
"wrote $out"
