# Tries the zip as on another computer: unpacked in a folder with spaces and Turkish letters, PATH with the
# Windows folders only, no other variables of this session, and the development folders renamed meanwhile.
# Copy this file out of the repository before running it. -Restore only puts the folder names back.
param([string]$Zip, [string]$Scene, [switch]$Restore)
$ErrorActionPreference = 'Stop'
$root = 'D:\agent-render'
$dev = 'app', 'build', 'cycles', 'tools', 'bench', 'optix-dev-9.0.0', 'cache'
function Reset-Names {
    foreach ($d in $dev) {
        if ((Test-Path "$root\$d.closed") -and -not (Test-Path "$root\$d")) { Rename-Item "$root\$d.closed" $d }
    }
}
if ($Restore) { Reset-Names; return }

$place = "$root\out\Yeni klasör ğüşı $(Get-Date -Format HHmmss)"
New-Item -ItemType Directory $place | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($Zip, $place)
Copy-Item $Scene "$place\sahne.glb"
$exe = (Get-ChildItem $place -Recurse -Filter agent-render.exe).FullName
$program = Split-Path $exe

function New-Clean([string]$arguments) {
    $p = [Diagnostics.ProcessStartInfo]::new($exe, $arguments)
    $p.UseShellExecute = $false; $p.WorkingDirectory = $place
    $p.RedirectStandardOutput = $true; $p.RedirectStandardInput = $true
    $p.StandardOutputEncoding = [Text.UTF8Encoding]::new($false)
    $p.EnvironmentVariables.Clear()
    $e = @{ PATH = "$env:SystemRoot\System32;$env:SystemRoot"; SystemRoot = $env:SystemRoot; SystemDrive = 'C:'
            ComSpec = $env:ComSpec; ProgramData = $env:ProgramData; USERPROFILE = $env:USERPROFILE
            LOCALAPPDATA = $env:LOCALAPPDATA; APPDATA = $env:APPDATA; TEMP = "$place\temp"; TMP = "$place\temp" }
    foreach ($k in $e.Keys) { $p.EnvironmentVariables[$k] = $e[$k] }
    [Diagnostics.Process]::Start($p)
}
function Invoke-Clean([string]$arguments) {
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $p = New-Clean $arguments
    $p.StandardInput.Close()
    $text = $p.StandardOutput.ReadToEnd(); $p.WaitForExit()
    if ($text.Length -gt 330) { $text = $text.Substring(0, 330) + '...' }
    '{0} [{1:N2} s, exit {2}] {3}' -f $arguments, $watch.Elapsed.TotalSeconds, $p.ExitCode, $text.Trim()
}

New-Item -ItemType Directory "$place\temp" | Out-Null
try {
    foreach ($d in $dev) { if (Test-Path "$root\$d") { Rename-Item "$root\$d" "$d.closed" } }
    "closed: $((Get-ChildItem $root -Directory -Filter *.closed).Name -join ', ')"
    Invoke-Clean 'create kind=plane name=zemin size=[6,6] color=#808890'
    Invoke-Clean 'create kind=sphere name=top radius=0.5 position=[0,0.5,0] color=#c03020 roughness=0.2'
    Invoke-Clean 'create kind=camera name=kamera position=[2,1.5,3] look_at=[0,0.4,0] fov=35'
    Invoke-Clean 'render out=ilk.png'
    Invoke-Clean 'set target=top color=#2050c0'
    Invoke-Clean 'render out=ikinci.png'
    Invoke-Clean 'diff a=ilk.png b=ikinci.png out=fark.png'
    Invoke-Clean 'export path=ışık.glb'
    Invoke-Clean 'open path=ışık.glb'
    Invoke-Clean 'views out=yonler.png'
    Invoke-Clean 'open path=sahne.glb'
    Invoke-Clean 'render out=ev.png'

    $daemon = Get-Process agent-render | Where-Object Path -eq $exe
    $modules = $daemon.Modules.FileName | Sort-Object -Unique
    "modules: $($modules.Count), from the package: $(@($modules | Where-Object { $_.StartsWith($program) }).Count)"
    "elsewhere: $(@($modules | Where-Object { -not $_.StartsWith($program) -and $_ -notlike "$env:SystemRoot\*" }) -join '; ')"
    "runtime: $(@($modules | Where-Object { $_ -match '(msvcp|vcruntime)140' }) -join '; ')"

    $p = New-Clean 'mcp'
    $say = { param($o) $b = [Text.Encoding]::UTF8.GetBytes(($o | ConvertTo-Json -Depth 9 -Compress) + "`n")
             $p.StandardInput.BaseStream.Write($b, 0, $b.Length); $p.StandardInput.BaseStream.Flush() }
    & $say @{ jsonrpc = '2.0'; id = 1; method = 'initialize'; params = @{ protocolVersion = '2025-06-18'; capabilities = @{}
              clientInfo = @{ name = 'clean-test'; version = '1' } } }
    $null = $p.StandardOutput.ReadLine()
    & $say @{ jsonrpc = '2.0'; method = 'notifications/initialized' }
    & $say @{ jsonrpc = '2.0'; id = 2; method = 'tools/list' }
    $tools = ($p.StandardOutput.ReadLine() | ConvertFrom-Json).result.tools.name
    & $say @{ jsonrpc = '2.0'; id = 3; method = 'tools/call'; params = @{ name = 'render'; arguments = @{ samples = 8 } } }
    $content = ($p.StandardOutput.ReadLine() | ConvertFrom-Json).result.content
    "mcp: $($tools -join ' '); render returned $($content.type -join ' + ')"
    $p.StandardInput.Close(); $null = $p.WaitForExit(5000)
} finally {
    if (Test-Path $exe) { Invoke-Clean 'stop' }
    Start-Sleep 1
    Reset-Names
    "renamed back: $(-not (Get-ChildItem $root -Directory -Filter *.closed))"
}
"folder: $place"
