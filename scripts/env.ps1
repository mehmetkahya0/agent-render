$r = if ($env:AGENT_RENDER_ROOT) { $env:AGENT_RENDER_ROOT } else { Split-Path (Split-Path $PSScriptRoot) }
New-Item -ItemType Directory -Force "$r\logs", "$r\tmp", "$r\cache" | Out-Null
$env:TEMP="$r\tmp"; $env:TMP="$r\tmp"
$env:CARGO_HOME="$r\tools\cargo"; $env:RUSTUP_HOME="$r\tools\rustup"
$env:OPTIX_CACHE_PATH="$r\cache\optix"; $env:CUDA_CACHE_PATH="$r\cache\cuda"
$env:PIP_CACHE_DIR="$r\cache\pip"
$env:GIT_TERMINAL_PROMPT='0'
$env:PATH="$r\tools\cargo\bin;C:\Program Files\Microsoft Visual Studio\2022\Community\Common7\IDE\CommonExtensions\Microsoft\CMake\CMake\bin;$env:PATH"
