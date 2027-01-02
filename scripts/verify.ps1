#Requires -Version 7.5

$ErrorActionPreference = 'Stop'
trap { Write-Error $_; exit 1 }
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$savedPath = $env:PATH
Push-Location $repo
try {
    . (Join-Path $PSScriptRoot 'verify-env.ps1')
    & (Join-Path $PSScriptRoot 'doctor.ps1')
    $npmPrefix = (& npm prefix -g | Select-Object -Last 1)
    if ($LASTEXITCODE -ne 0) { throw 'Unable to locate the developer npm prefix.' }
    $pnpm = Join-Path $npmPrefix 'pnpm.cmd'
    $dotnet = Join-Path $env:ProgramFiles 'dotnet/dotnet.exe'

    $detEnv = New-DeterministicVerificationPath -OriginalPath $savedPath -ExtraToolDirs @($npmPrefix)
    Write-Host "Verification PATH: original=$($detEnv.OriginalLength) chars -> constructed=$($detEnv.ConstructedLength) chars ($($detEnv.EntryCount) entries)"

    function Invoke-Check($Executable, [string[]] $Arguments) {
        & $Executable @Arguments
        if ($LASTEXITCODE -ne 0) { throw "$Executable $($Arguments -join ' ') exited $LASTEXITCODE." }
    }

    Invoke-Check $pnpm @('install', '--frozen-lockfile', '--ignore-scripts')
    foreach ($check in 'lint', 'typecheck', 'test') { Invoke-Check $pnpm @($check) }
    Invoke-Check $pnpm @('--filter', '@macrovix/studio', 'build')
    & ./tests/contract/Test-Phase01Contracts.ps1
    & ./tests/contract/Test-Phase07Contracts.ps1
    Invoke-Check $dotnet @('restore', 'native/MacroVix.sln', '--locked-mode')
    Invoke-Check $dotnet @('build', 'native/MacroVix.sln', '--no-restore', '-warnaserror')
    # The synthetic worker fixture is deliberately outside the product solution;
    # build it so fresh-clone external_worker tests have their prerequisite.
    Invoke-Check $dotnet @('build', 'native/src/MacroVix.SyntheticWorker/MacroVix.SyntheticWorker.csproj', '-c', 'Debug')
    Invoke-Check $dotnet @('run', '--project', 'native/tests/MacroVix.Protocol.Tests', '--no-build')

    # Desktop verification against the real production app. Cargo locates MSVC itself,
    # so only the deterministic minimal toolchain PATH is needed here.
    $env:Path = $detEnv.Path
    Invoke-Check $pnpm @('--filter', '@macrovix/studio', 'exec', 'tauri', 'build', '--no-bundle')
    & (Join-Path $PSScriptRoot 'desktop-smoke.ps1')
    if ($LASTEXITCODE -ne 0) { throw 'desktop-smoke.ps1 failed.' }
    Invoke-Check node @('apps/studio/e2e/desktop-ui.mjs')
    # Mock-connected UI verification needs the debug build and the .NET mock bridge.
    Invoke-Check cargo @('build', '--locked', '-p', 'macrovix-studio')
    Invoke-Check node @('apps/studio/e2e/desktop-mock.mjs')
    Invoke-Check node @('apps/studio/e2e/stage-ai-acceptance.mjs')

    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $location = & $vswhere -products Microsoft.VisualStudio.Product.BuildTools `
        -version '[17.14.37906.3,17.14.37906.4)' -property installationPath
    if ($LASTEXITCODE -ne 0 -or @($location).Count -ne 1) { throw 'Cannot select the pinned Build Tools installation.' }
    $vcvars = Join-Path $location 'VC/Auxiliary/Build/vcvarsall.bat'
    $powershell = (Get-Process -Id $PID).Path
    $process = [Diagnostics.ProcessStartInfo]::new("$env:SystemRoot\System32\cmd.exe")
    $process.WorkingDirectory = $repo
    $process.UseShellExecute = $false
    $process.Environment['PATH'] = $detEnv.Path
    $process.Arguments = '/d /c call "' + $vcvars + '" amd64 10.0.26100.0 -vcvars_ver=14.44' +
        ' && "' + $powershell + '" -NoProfile -File tools/compatibility-runner/Test-ApiMetadataExporter.ps1' +
        ' && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings' +
        ' && cargo test --locked --workspace && cargo test --locked -p macrovix-ipc-client -- --ignored' +
        ' --skip authorized_native_read_only_handshake'
    $child = [Diagnostics.Process]::Start($process)
    try {
        $child.WaitForExit()
        if ($child.ExitCode -ne 0) { throw "Windows Rust verification exited $($child.ExitCode)." }
    }
    finally { $child.Dispose() }
}
finally {
    $env:PATH = $savedPath
    Pop-Location
}
