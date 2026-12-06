$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
function Run([scriptblock] $Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "Windows build failed with exit code $LASTEXITCODE" }
}
if ([System.Runtime.InteropServices.RuntimeInformation]::ProcessArchitecture -ne 'X64') { throw 'Windows x64 host is required' }
$env:TAURI_CONFIG = '{"bundle":{"externalBin":[],"targets":[]},"app":{"enableGTKAppId":false}}'
$env:CEF_PATH = (python scripts/prepare-cef-windows.py | Select-Object -Last 1)
if ($LASTEXITCODE -ne 0) { throw 'Could not prepare pinned CEF' }
$env:PATH = "$env:CEF_PATH;$env:PATH"
Run { cargo fmt --all --check }
Run { cargo test --lib --locked }
Run { cargo clippy --lib --locked -- -D warnings }
Run { cargo build --lib --release --locked --features custom-protocol }
Run { cargo build --example windows_smoke --release --locked --features custom-protocol }
Push-Location updater
try {
    $env:CGO_ENABLED = '0'
    Run { go test -mod=readonly ./... }
    Run { go build -mod=readonly -trimpath -ldflags '-s -w' -o ..\target\windows-bundle\elo-updater.exe . }
} finally { Pop-Location }
$bundle = (Resolve-Path 'target/windows-bundle').Path
Copy-Item 'target/release/elo_talks.dll' "$bundle\elo-talks.dll"
# The official matching bootstrap supplies the sandbox broker to RunWinMain.
Copy-Item "$env:CEF_PATH\bootstrap.exe" "$bundle\elo-talks.exe"
foreach ($file in (Get-ChildItem $env:CEF_PATH -File)) {
    if ($file.Extension -in @('.dll', '.pak', '.dat', '.bin', '.json')) { Copy-Item $file.FullName $bundle }
}
Copy-Item "$env:CEF_PATH\locales" "$bundle\locales" -Recurse -Force
Copy-Item 'src-tauri/icons/icon.ico' "$bundle\app.ico"
Copy-Item "$env:CEF_PATH\LICENSE.txt" "$bundle\licenses\cef-LICENSE.txt"
Copy-Item "$env:CEF_PATH\CREDITS.html" "$bundle\licenses\cef-CREDITS.html"
Copy-Item 'LICENSE' "$bundle\licenses\Elo-Talks-LICENSE"
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$visualStudio = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$redist = Get-ChildItem "$visualStudio\VC\Redist\MSVC" -Directory |
    Where-Object { $_.Name -match '^\d+(\.\d+)+$' -and (Test-Path (Join-Path $_.FullName 'x64\Microsoft.VC143.CRT')) } |
    Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1
if (-not $redist) { throw 'App-local x64 Visual C++ runtime was not found' }
Get-ChildItem (Join-Path $redist.FullName 'x64\Microsoft.VC143.CRT') -Filter '*.dll' | Copy-Item -Destination $bundle
$smoke = 'target\windows-smoke'
New-Item $smoke -ItemType Directory -Force | Out-Null
Copy-Item "$bundle\*" $smoke -Recurse -Force
Remove-Item "$smoke\elo-talks.dll", "$smoke\elo-talks.exe"
Copy-Item 'target/release/examples/windows_smoke.dll' "$smoke\windows_smoke.dll"
Copy-Item "$env:CEF_PATH\bootstrapc.exe" "$smoke\windows_smoke.exe"
# Driver and native checks run only in the separate disposable-runner validation step.
$version = (Get-Content 'src-tauri/tauri.conf.json' | ConvertFrom-Json).version
$output = 'target/windows-installers'
Run { python scripts/windows_installer.py --bundle $bundle --output $output --driver target/windows-dependencies/Dokan_x64.msi --version $version }
Run { dotnet tool install wix --version 6.0.2 --tool-path target\wix }
$env:DOTNET_ROLL_FORWARD = 'Major'
$wix = (Resolve-Path 'target/wix/wix.exe').Path
Run { & $wix extension add -g WixToolset.BootstrapperApplications.wixext/6.0.2 }
Run { & $wix build "$output\Package.wxs" -arch x64 -o "$output\Elo.Talks_${version}_x64.msi" }
Run { & $wix build "$output\Bundle.wxs" -arch x64 -ext WixToolset.BootstrapperApplications.wixext/6.0.2 -o "$output\Elo.Talks_${version}_x64-setup.exe" }
$files = foreach ($name in @("Elo.Talks_${version}_x64.msi", "Elo.Talks_${version}_x64-setup.exe")) {
    $path = Join-Path $output $name
    @{ name = $name; sha256 = (Get-FileHash $path -Algorithm SHA256).Hash.ToLowerInvariant(); size = (Get-Item $path).Length }
}
$metadata = @{ platform = 'windows'; architecture = 'x64'; version = $version; commit = $env:GITHUB_SHA; sandbox = 'CEF bootstrap broker required'; files = @($files) }
$metadata | ConvertTo-Json -Depth 5 | Set-Content "$output/windows-build.json" -Encoding utf8
