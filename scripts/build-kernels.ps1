# Builds the CUDA kernels for every RTX generation: 20 (sm_75), 30 (sm_86), 40 (sm_89), 50 (sm_120),
# and one PTX that the driver can translate for later cards. Resumes where it stopped.
$root = if ($env:AGENT_RENDER_ROOT) { $env:AGENT_RENDER_ROOT } else { (Split-Path (Split-Path $PSScriptRoot)) }
. "$PSScriptRoot\env.ps1"
$vs = 'C:\Program Files\Microsoft Visual Studio\2022\Community'
cmd /c "`"$vs\VC\Auxiliary\Build\vcvars64.bat`" >nul 2>nul && set" | ForEach-Object {
    if ($_ -match '^([^=]+)=(.*)$') { Set-Item "env:$($matches[1])" $matches[2] }
}
$env:TEMP = "$root\tmp"; $env:TMP = "$root\tmp"; $env:VSLANG = '1033'
(Get-Process -Id $PID).PriorityClass = 'BelowNormal'
$log = "$root\logs\kernels.log"
cmd /c "cmake -S `"$root\cycles`" -B `"$root\build`" `"-DCYCLES_CUDA_BINARIES_ARCH=sm_75;sm_86;sm_89;sm_120;compute_75`" > `"$log`" 2>&1"
if ($LASTEXITCODE) { Get-Content $log -Tail 20; exit 1 }
cmd /c "cmake --build `"$root\build`" --target cycles_kernel_cuda -j 5 >> `"$log`" 2>&1"
if ($LASTEXITCODE) { Get-Content $log -Tail 20; exit 1 }
Get-ChildItem "$root\build\src\kernel\device\cuda" -Filter 'kernel_*.zst' | ForEach-Object { '{0}  {1:N1} MB' -f $_.Name, ($_.Length / 1MB) }
