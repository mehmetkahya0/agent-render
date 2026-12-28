# Makes the portable folder and zip in <root>\out from app\dist (run install.ps1 and build-kernels.ps1 first).
param([string]$Version = '1.0.0-studio-en')
$ErrorActionPreference = 'Stop'
if ($Version -notmatch '^\d+\.\d+\.\d+(-[a-zA-Z0-9.-]+)?$') { throw 'Invalid version' }
$app = Split-Path $PSScriptRoot
$root = Split-Path $app
$built = (& "$app\dist\agent-render.exe" --version | ConvertFrom-Json).result.version
if ($built -ne ($Version -split '-')[0]) { throw "dist version is $built, expected $Version" }
$runtime = "$root\tools\vc143"
& "$PSScriptRoot\runtime.ps1" -Destination $runtime
$name = "agent-render-$Version-windows-x64"
$out = "$root\out\$name"
if (Test-Path $out) { throw "$out exists already; move it away or give another -Version" }
New-Item -ItemType Directory -Force "$out\lib", "$out\license\cycles" | Out-Null

# Only needed for the Hydra, Python and Vulkan parts of Cycles, which the bridge does not use.
$unused = '^(usd_ms|MaterialX.*|python3.*|vulkan-1|epoxy-0|OpenEXRUtil)\.dll$'
Get-ChildItem "$app\dist\*.dll" | Where-Object Name -notmatch $unused | Copy-Item -Destination $out
Copy-Item "$app\dist\agent-render.exe", "$app\README.md", "$app\NOTICE.md" $out
& "$PSScriptRoot\build-studio.ps1" -Destination $out
Copy-Item "$app\docs", "$app\examples" $out -Recurse
New-Item -ItemType Directory "$out\blender" | Out-Null
Copy-Item "$app\blender\agent_render_export.py" "$out\blender"

# Signed app-local runtime from the verified VS redistributable, never from System32.
foreach ($file in 'msvcp140.dll', 'msvcp140_1.dll', 'msvcp140_2.dll', 'msvcp140_atomic_wait.dll',
                  'msvcp140_codecvt_ids.dll', 'vcruntime140.dll', 'vcruntime140_1.dll', 'vcruntime140_threads.dll','concrt140.dll') {
    $path = "$runtime\$file"
    if ((Get-AuthenticodeSignature $path).Status -ne 'Valid') { throw "$path is not signed" }
    if ((Get-Item $path).VersionInfo.FileVersionRaw -lt [version]'14.44') { throw "$path is too old" }
    Copy-Item $path $out
}

Copy-Item "$app\dist\lib\kernel_optix*.zst" "$out\lib"
foreach ($file in 'kernel_sm_75.cubin', 'kernel_sm_86.cubin', 'kernel_sm_89.cubin', 'kernel_sm_120.cubin', 'kernel_compute_75.ptx') {
    Copy-Item "$root\build\src\kernel\device\cuda\$file.zst" "$out\lib"
}
Copy-Item "$root\cycles\install\license\*" "$out\license\cycles" -Recurse
Copy-Item "$app\licenses\*" "$out\license"

Add-Type -AssemblyName System.IO.Compression.FileSystem
$files = Get-ChildItem $out -File -Recurse | Sort-Object FullName
$files | ForEach-Object {
    "$((Get-FileHash -LiteralPath $_.FullName).Hash)  $($_.FullName.Substring($out.Length + 1).Replace('\','/'))"
} | Set-Content "$out\SHA256SUMS.txt" -Encoding utf8
$zip = "$root\out\$name.zip"
if (Test-Path $zip) { throw "$zip exists already" }
[IO.Compression.ZipFile]::CreateFromDirectory($out, $zip, 'Optimal', $true)
"$((Get-FileHash $zip).Hash)  $name.zip" | Set-Content "$zip.sha256" -Encoding ascii
$size = (Get-ChildItem $out -Recurse -File | Measure-Object Length -Sum).Sum
'{0}: {1:N0} MB, zip {2:N0} MB, SHA256 {3}' -f $out, ($size / 1MB), ((Get-Item $zip).Length / 1MB), (Get-FileHash $zip).Hash
