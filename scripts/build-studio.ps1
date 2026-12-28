param([string]$Destination=(Join-Path (Split-Path $PSScriptRoot) 'dist'))
$ErrorActionPreference='Stop'
$app=Split-Path $PSScriptRoot
$fx="$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319"
$sdk=(& dotnet --version).Trim()
$csc=Join-Path (Split-Path (Get-Command dotnet.exe).Source) "sdk\$sdk\Roslyn\bincore\csc.dll"
$refs=@('mscorlib','System','System.Core','System.Drawing','System.Windows.Forms','System.Web.Extensions','System.Xml','System.Xaml','WPF\PresentationFramework','WPF\PresentationCore','WPF\WindowsBase') | ForEach-Object {"/r:$fx\$_.dll"}
& dotnet $csc /nologo /nostdlib /target:winexe /platform:x64 /optimize+ /codepage:65001 $refs "/resource:$app\studio\Main.xaml,Main.xaml" "/out:$Destination\Agent Render Studio.exe" "$app\studio\Studio.cs" "$app\studio\Orbit.cs" "$app\studio\Geometry.cs"
if($LASTEXITCODE){throw 'Studio build failed'}
