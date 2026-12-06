$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
function Run([scriptblock] $Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "Dependency build failed with exit code $LASTEXITCODE" }
}
Run { python scripts/prepare-windows-dependencies.py }
$base = (Resolve-Path 'target/windows-dependencies').Path
$source = Join-Path $base 'cppcryptfs'
$openssl = Join-Path $base 'openssl'
$prefix = Join-Path $base 'openssl-built'
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$visualStudio = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
if (-not $visualStudio) { throw 'Visual Studio C++ tools are required' }
# Import the developer environment without invoking commands built from user input.
$developer = Join-Path $visualStudio 'Common7\Tools\Launch-VsDevShell.ps1'
& $developer -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
if (-not (Get-Command cl.exe -ErrorAction SilentlyContinue)) { throw 'Visual C++ developer environment unavailable' }
if (-not (Get-Command perl.exe -ErrorAction SilentlyContinue)) { throw 'Perl is required to build the pinned OpenSSL source' }
$env:PATH = (Join-Path $base 'nasm\nasm-2.16.03') + ';' + $env:PATH
Run { nasm.exe -v }
$headerCheck = Join-Path $base 'dokan-header-check.cpp'
'#include <dokan/dokan.h>' | Set-Content $headerCheck -Encoding ascii
Run { cl.exe /nologo /Zs /TP "/I$base\dokan-include" $headerCheck }
$inputs = Get-Content (Join-Path $base 'inputs.json') -Raw | ConvertFrom-Json
$stamp = $inputs.'openssl-3.5.9.tar.gz'.sha256 + ':' + (Get-FileHash "$openssl\Configurations\10-main.conf" -Algorithm SHA256).Hash + ':' + $env:VCToolsVersion + ':VC-WIN64A,no-shared,no-tests'
$stampFile = Join-Path $prefix 'elo-build-inputs.txt'
$cacheValid = (Test-Path $stampFile) -and ((Get-Content $stampFile -Raw).Trim() -eq $stamp)
if (-not $cacheValid -or -not (Test-Path "$prefix\lib\libcrypto.lib")) {
    if (Test-Path $prefix) { Remove-Item $prefix -Recurse -Force }
    Push-Location $openssl
    try {
        Run { perl Configure VC-WIN64A no-shared no-tests "--prefix=$prefix" }
        Run { nmake }
        Run { nmake install_sw }
        $stamp | Set-Content $stampFile -Encoding utf8
    } finally { Pop-Location }
}
$output = Join-Path $base 'built'
New-Item $output -ItemType Directory -Force | Out-Null
# Preserve upstream Spectre mitigation and CFG. Missing MFC/Spectre tools must fail.
Run { msbuild "$source\cppcryptfs.sln" /m /t:cppcryptfs,cppcryptfsctl /p:Configuration=Release /p:Platform=x64 /p:PlatformToolset=v143 "/p:OutDir=$output\" "/p:OutputPath=$output\" }
$bundle = 'target\windows-bundle'
New-Item $bundle -ItemType Directory -Force | Out-Null
Copy-Item "$output\cppcryptfs.exe" "$bundle\elo-vault-host.exe"
Copy-Item "$output\cppcryptfsctl.exe" "$bundle\elo-vault-control.exe"
Copy-Item "$base\dokan-sdk\x64\Release\dokan2.dll" "$bundle\dokan2.dll"
$licenses = Join-Path $bundle 'licenses'
New-Item $licenses -ItemType Directory -Force | Out-Null
Copy-Item "$source\LICENSE.txt" "$licenses\cppcryptfs-LICENSE"
Copy-Item "$openssl\LICENSE.txt" "$licenses\OpenSSL-LICENSE.txt"
Copy-Item "$base\rapidjson\license.txt" "$licenses\RapidJSON-LICENSE.txt"
Copy-Item "$base\dokany\license.lgpl.txt" "$licenses\Dokany-LICENSE.txt"
Copy-Item "$base\dokany\license.mit.txt" "$licenses\Dokany-MIT-LICENSE.txt"
Copy-Item "$base\inputs.json" "$licenses\windows-inputs.json"
