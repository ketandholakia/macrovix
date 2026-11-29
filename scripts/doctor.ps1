#Requires -Version 7.5

$ErrorActionPreference = 'Stop'

function Assert-NativeVersion($Command, [string[]] $Arguments, [string] $Expected) {
    $actual = & $Command @Arguments | Out-String
    if ($LASTEXITCODE -ne 0 -or $actual.Trim() -notmatch $Expected) {
        throw "Unexpected version from $Command`: $($actual.Trim())"
    }
    Write-Host "PASS $($actual.Trim())"
}

$rustup = Join-Path $HOME '.cargo/bin/rustup.exe'
$dotnet = Join-Path $env:ProgramFiles 'dotnet/dotnet.exe'
$npmPrefix = (& npm prefix -g | Select-Object -Last 1)
if ($LASTEXITCODE -ne 0) { throw 'Unable to locate the developer npm prefix.' }
$pnpm = Join-Path $npmPrefix 'pnpm.cmd'
foreach ($tool in $rustup, $dotnet, $pnpm) {
    if (-not (Test-Path -LiteralPath $tool -PathType Leaf)) { throw "Missing tool: $tool" }
}

Assert-NativeVersion node @('--version') '^v26\.13\.1$'
Assert-NativeVersion $pnpm @('--version') '^12\.23\.0$'
Assert-NativeVersion $dotnet @('--version') '^10\.0\.404$'
Assert-NativeVersion $rustup @('run', '1.100.1-x86_64-pc-windows-msvc', 'rustc', '-V') '^rustc 1\.100\.1\b'
Assert-NativeVersion $rustup @('run', '1.100.1-x86_64-pc-windows-msvc', 'cargo', '-V') '^cargo 1\.100\.1\b'

$programFilesX86 = ${env:ProgramFiles(x86)}
$vswhere = Join-Path $programFilesX86 'Microsoft Visual Studio/Installer/vswhere.exe'
$instances = & $vswhere -products Microsoft.VisualStudio.Product.BuildTools `
    -requires Microsoft.VisualStudio.Workload.VCTools `
              Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
              Microsoft.VisualStudio.Component.Windows11SDK.26100 -format json | Out-String
if ($LASTEXITCODE -ne 0) { throw 'Build Tools discovery failed.' }
$installation = @($instances | ConvertFrom-Json | Where-Object {
    $_.installationVersion -eq '17.14.37906.3' -and $_.isComplete -and $_.isLaunchable -and -not $_.isRebootRequired
})
if ($installation.Count -ne 1) { throw 'Expected one complete Build Tools 17.14.45 installation.' }

$kits = Join-Path $programFilesX86 'Windows Kits/10'
foreach ($file in 'Include/10.0.26100.0/um/Windows.h', 'Lib/10.0.26100.0/um/x64/kernel32.lib') {
    if (-not (Test-Path -LiteralPath (Join-Path $kits $file) -PathType Leaf)) { throw "Missing Windows SDK file: $file" }
}
$webview = Get-ItemProperty 'HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\*',
    'HKCU:\Software\Microsoft\EdgeUpdate\Clients\*' -ErrorAction SilentlyContinue |
    Where-Object { $_.name -eq 'Microsoft Edge WebView2 Runtime' -and $_.pv -match '^[1-9]\d*\.' } |
    Select-Object -First 1
if (-not $webview) { throw 'Registered WebView2 Evergreen runtime was not found.' }
Write-Host "PASS Build Tools $($installation[0].installationVersion), SDK 10.0.26100.0, WebView2 $($webview.pv)"
