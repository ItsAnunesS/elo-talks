param([ValidateSet('all','native','installers')][string] $Phase = 'all')
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true') { throw 'Native installer checks require a disposable GitHub runner' }
function Run([scriptblock] $Command) { & $Command; if ($LASTEXITCODE -ne 0) { throw "Windows native check failed with exit code $LASTEXITCODE" } }
function Install([string] $File, [string[]] $Arguments) {
    $process = Start-Process -FilePath $File -ArgumentList $Arguments -PassThru -Wait
    if ($process.ExitCode -notin @(0,3010)) { throw "Windows installer failed with exit code $($process.ExitCode)" }
}
if ($Phase -ne 'installers') {
    $driver = (Resolve-Path 'target/windows-dependencies/Dokan_x64.msi').Path
    Install msiexec.exe @('/i', "`"$driver`"", '/qn', '/norestart')
    $smoke = (Resolve-Path 'target/windows-smoke/windows_smoke.exe').Path
    Run { & $smoke vault }
    Run { & $smoke shell }
}
if ($Phase -eq 'native') { exit 0 }
$version = (Get-Content 'src-tauri/tauri.conf.json' | ConvertFrom-Json).version
$output = (Resolve-Path 'target/windows-installers').Path
$installed = Join-Path $env:LOCALAPPDATA 'Programs\Elo Talks\elo-talks.exe'
# Do not launch the installed controller: its default paths would be real per-user app data.
foreach ($package in @(@{ file='msiexec.exe'; install=@('/i', "`"$output\Elo.Talks_${version}_x64.msi`"", '/qn', '/norestart'); uninstall=@('/x', "`"$output\Elo.Talks_${version}_x64.msi`"", '/qn', '/norestart') }, @{ file="$output\Elo.Talks_${version}_x64-setup.exe"; install=@('/install','/quiet','/norestart'); uninstall=@('/uninstall','/quiet','/norestart') })) {
    try {
        Install $package.file $package.install
        if (-not (Test-Path $installed) -or -not (Test-Path (Join-Path (Split-Path $installed) 'elo-talks.dll'))) { throw 'Installed bootstrap or application DLL missing' }
    } finally { Install $package.file $package.uninstall }
    if (Test-Path $installed) { throw 'Uninstall left the application executable behind' }
}
