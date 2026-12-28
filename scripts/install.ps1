# Builds the program and puts everything it needs into app\dist (nothing is installed elsewhere).
#   -Ocio <config.ocio>  use an OpenColorIO configuration that is already on this machine
param([string]$Ocio, [switch]$SkipBuild)
$ErrorActionPreference = 'Stop'
$app = Split-Path $PSScriptRoot
$root = Split-Path $app
$cycles = "$root\cycles\install"
$dist = "$app\dist"
. "$PSScriptRoot\env.ps1"

# The libraries were built with MSVC 14.44. Older runtimes crash at start (0xC0000142), so the
# runtime comes from Windows and never from the 14.36 files that Cycles' own install step adds.
$need = [version]'14.44'
foreach ($name in 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll') {
    $file = Get-Item "$env:SystemRoot\System32\$name" -ErrorAction SilentlyContinue
    $have = if ($file) { [version]('{0}.{1}' -f $file.VersionInfo.FileMajorPart, $file.VersionInfo.FileMinorPart) }
    if (-not $have -or $have -lt $need) {
        throw "$name $have is too old; install the Microsoft Visual C++ 2015-2022 x64 runtime $need or newer"
    }
}
$runtime = '^(msvcp140|vcruntime140|concrt140|vccorlib140|ucrtbase|api-ms-win-)'

if (-not $SkipBuild) {
    & "$PSScriptRoot\build-bridge.ps1"
    if ($LASTEXITCODE) { throw 'bridge build failed' }
    cmd /c "cargo build --release --locked --manifest-path `"$app\Cargo.toml`" 2>&1"
    if ($LASTEXITCODE) { throw 'cargo build failed' }
}

# Leave other sessions and unsaved scenes alone.
if (Get-Process agent-render -ErrorAction SilentlyContinue | Where-Object Path -eq "$dist\agent-render.exe") {
    throw 'Save your dist scene and stop its daemon before updating'
}
New-Item -ItemType Directory -Force "$dist\lib", "$dist\data", "$dist\license" | Out-Null
Get-ChildItem "$cycles\*.dll" |
    Where-Object { $_.Name -notmatch $runtime -and $_.Name -notmatch '(_d_[\d_]+|\dd)\.dll$' } |
    Copy-Item -Destination $dist
Get-ChildItem "$cycles\lib" -File | Where-Object Name -notmatch '_osl' | Copy-Item -Destination "$dist\lib"
Copy-Item "$cycles\license\*" "$dist\license" -Recurse -Force
Copy-Item "$root\build\bin\cycles_bridge.dll", "$app\target\release\agent-render.exe", "$app\NOTICE.md" $dist

$bad = Get-ChildItem "$dist\*.dll" | Where-Object Name -match $runtime
if ($bad) { throw "old runtime files in dist: $($bad.Name -join ', ')" }

if ($Ocio) {
    $json = @{ ocio_config = (Resolve-Path $Ocio).Path } | ConvertTo-Json
    [IO.File]::WriteAllText("$dist\data\settings.json", $json)
}
$session = $env:AGENT_RENDER_SESSION
try {
    $env:AGENT_RENDER_SESSION = "install-$PID"
    & "$dist\agent-render.exe" status
    if ($LASTEXITCODE) { throw 'the installed program does not start' }
} finally {
    & "$dist\agent-render.exe" stop
    $env:AGENT_RENDER_SESSION = $session
}
