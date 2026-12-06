$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
function Run([scriptblock] $Command) {
    & $Command
    if ($LASTEXITCODE -ne 0) { throw "Windows build failed with exit code $LASTEXITCODE" }
}
$bundle = (Resolve-Path 'target/windows-bundle').Path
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
