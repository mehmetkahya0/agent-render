# Builds cycles_bridge.dll inside the existing Cycles build tree. The Cycles source is not modified.
$root = if($env:AGENT_RENDER_ROOT){ $env:AGENT_RENDER_ROOT } else { (Split-Path (Split-Path $PSScriptRoot)) }
. "$PSScriptRoot\env.ps1"
$vs='C:\Program Files\Microsoft Visual Studio\2022\Community'
cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul 2>nul && set" | ForEach-Object { if($_ -match '^([^=]+)=(.*)$'){ Set-Item "env:$($matches[1])" $matches[2] } }
$env:TEMP="$root\tmp"; $env:TMP="$root\tmp"; $env:VSLANG='1033'
$inject=((Split-Path $PSScriptRoot -Parent) + '\bridge\inject.cmake').Replace('\','/')
$log="$root\logs\bridge-build.log"
cmd /c "cmake -S `"$root\cycles`" -B `"$root\build`" -DCMAKE_PROJECT_INCLUDE=`"$inject`" > `"$log`" 2>&1"
if($LASTEXITCODE -ne 0){ Get-Content $log -Tail 25; exit 1 }
cmd /c "cmake --build `"$root\build`" --target cycles_bridge -j 12 >> `"$log`" 2>&1"
$code=$LASTEXITCODE
if($code -ne 0){ Select-String $log -Pattern 'error [A-Z]+\d+|: error|unresolved|FAILED' | Select-Object -First 30 | ForEach-Object { $_.Line.Substring(0,[Math]::Min(330,$_.Line.Length)) } }
exit $code
