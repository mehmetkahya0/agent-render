# Isolated PATH and Unicode test directory. Never move development folders.
param([string]$Zip, [string]$Scene)
$ErrorActionPreference = 'Stop'
$root = Split-Path (Split-Path $PSScriptRoot)
$Zip = (Resolve-Path -LiteralPath $Zip).Path
if ((Get-FileHash $Zip).Hash -ne ((Get-Content "$Zip.sha256") -split ' ')[0]) { throw 'ZIP checksum mismatch' }
$place = "$root\tmp\Portable test ğüşı $([guid]::NewGuid().ToString('N').Substring(0,8))"
New-Item -ItemType Directory $place | Out-Null
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::ExtractToDirectory($Zip, $place)
Copy-Item $Scene "$place\scene.glb"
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
    if ($p.ExitCode -or !(($text | ConvertFrom-Json).ok)) { throw "Failed $arguments $text" }
    if ($text.Length -gt 330) { $text = $text.Substring(0, 330) + '...' }
    '{0} [{1:N2} s, exit {2}] {3}' -f $arguments, $watch.Elapsed.TotalSeconds, $p.ExitCode, $text.Trim()
}

New-Item -ItemType Directory "$place\temp" | Out-Null
try {
    foreach ($line in Get-Content "$program\SHA256SUMS.txt" -Encoding utf8) {
        $hash, $name = $line -split '  ',2
        if ((Get-FileHash -LiteralPath (Join-Path $program $name)).Hash -ne $hash) { throw "Bad checksum: $name" }
    }
    Invoke-Clean 'doctor'
    Invoke-Clean 'create kind=plane name=ground size=[6,6] color=#808890'
    Invoke-Clean 'create kind=sphere name=top radius=0.5 position=[0,0.5,0] color=#c03020 roughness=0.2'
    Invoke-Clean 'create kind=camera name=camera position=[2,1.5,3] look_at=[0,0.4,0] fov=35'
    Invoke-Clean 'render out=first.png'
    Invoke-Clean 'set target=top color=#2050c0'
    Invoke-Clean 'render out=second.png'
    Invoke-Clean 'diff a=first.png b=second.png out=difference.png'
    Invoke-Clean 'export path=ışık.glb'
    Invoke-Clean 'open path=ışık.glb'
    Invoke-Clean 'views out=views.png'
    Invoke-Clean 'open path=scene.glb'
    Invoke-Clean 'render out=house.png'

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
    if ('image' -notin $content.type -or 'boolean' -notin $tools) { throw 'Missing MCP response' }
    Invoke-Clean ('batch "@' + $program + '\examples\camera.json"')
    Invoke-Clean 'export path=camera.glb'
} finally {
    if (Test-Path $exe) { Invoke-Clean 'stop' }
}
"folder: $place"
