# Loads <repo>\.env (KEY=VALUE lines, '#' comments, optional quotes) into the process environment.
# A variable that is already set is never overwritten. Dot-source it:  . "$PSScriptRoot\..\..\tools\env.ps1"
# The file is local (git-ignored); .env.example lists the variables.
$script:XivsimRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$envFile = Join-Path $script:XivsimRoot '.env'
if (Test-Path -LiteralPath $envFile) {
    foreach ($line in Get-Content -LiteralPath $envFile) {
        if ($line -match '^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(.*?)\s*$') {
            $k = $Matches[1]; $v = $Matches[2]
            if ($v.Length -ge 2 -and (($v[0] -eq '"' -and $v[-1] -eq '"') -or ($v[0] -eq "'" -and $v[-1] -eq "'"))) { $v = $v.Substring(1, $v.Length - 2) }
            if ($v -ne '' -and -not [Environment]::GetEnvironmentVariable($k)) { [Environment]::SetEnvironmentVariable($k, $v) }
        }
    }
}
# Throws a readable error when a required variable is missing after the load.
function Get-XivsimVar([string]$Name, [string]$What) {
    $v = [Environment]::GetEnvironmentVariable($Name)
    if (-not $v) { throw "$Name is not set ($What). Copy .env.example to .env and fill it in." }
    $v
}
