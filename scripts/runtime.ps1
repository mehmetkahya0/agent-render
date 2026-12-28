# Pin the x64 redistributable from Microsoft's Visual Studio 17 release catalog.
# No changes to Windows, PATH or the machine-wide runtime.
param([string]$Destination = (Join-Path (Split-Path (Split-Path $PSScriptRoot)) 'tools\vc143'))
$ErrorActionPreference = 'Stop'
$sha = '4aaf54db0bfc9435f7c3660e1a00237a4b556042bfeea64bde44c2e0194e6ee5'
$file = 'Microsoft.VC.14.44.17.14.CRT.Redist.X64.base.vsix'
$url = "https://download.visualstudio.microsoft.com/download/pr/45d3b8dd-bced-4b37-9974-142f748d710c/$sha/$file"
$downloads = Join-Path (Split-Path (Split-Path $PSScriptRoot)) 'downloads'
New-Item -ItemType Directory -Force $downloads, $Destination | Out-Null
$archive = Join-Path $downloads $file
if (!(Test-Path -LiteralPath $archive)) { Invoke-WebRequest -UseBasicParsing $url -OutFile $archive }
if ((Get-FileHash -LiteralPath $archive).Hash -ne $sha) { throw 'Unexpected VC redistributable checksum' }
Add-Type -AssemblyName System.IO.Compression.FileSystem
$zip = [IO.Compression.ZipFile]::OpenRead($archive)
try {
    foreach ($dll in 'msvcp140.dll','msvcp140_1.dll','msvcp140_2.dll','msvcp140_atomic_wait.dll',
                     'msvcp140_codecvt_ids.dll','vcruntime140.dll','vcruntime140_1.dll','vcruntime140_threads.dll','concrt140.dll') {
        $entry = $zip.GetEntry("Contents/VC/Redist/MSVC/14.44.35112/x64/Microsoft.VC143.CRT/$dll")
        if (!$entry) { throw "Missing $dll" }
        $path = Join-Path $Destination $dll
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $path, $true)
        $sig = Get-AuthenticodeSignature -LiteralPath $path
        if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation,') {
            throw "Invalid Microsoft signature for $dll"
        }
        "$dll $((Get-Item $path).VersionInfo.FileVersion)"
    }
} finally { $zip.Dispose() }
