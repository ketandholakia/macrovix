$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot '..\..\scripts\verify-env.ps1')

$beforePath = $env:PATH

# 1. Long inherited PATH (>8000 chars) + duplicate entries + spaces
$longSegments = 1..220 | ForEach-Object { "C:\Fake Tool Dir With Spaces\Sub Dir $_" }
$dupCargo = "$env:USERPROFILE\.cargo\bin"
$longPath = (($longSegments + @($dupCargo, "$dupCargo\", "$dupCargo".ToUpperInvariant(), "C:\Program Files\dotnet", "C:\Program Files\nodejs")) -join ';')
if ($longPath.Length -le 8000) { throw "Expected synthetic long PATH > 8000 chars, got $($longPath.Length)" }

$det = New-DeterministicVerificationPath -OriginalPath $longPath
if ($det.ConstructedLength -ge 1500) { throw "Constructed PATH too long: $($det.ConstructedLength)" }
$entries = $det.Path -split ';'
$cargoMatches = @($entries | Where-Object { $_ -ieq $dupCargo })
if ($cargoMatches.Count -ne 1) { throw "Expected exactly 1 Cargo entry, got $($cargoMatches.Count)" }
if (-not ($entries -contains 'C:\Program Files\dotnet')) { throw 'Directory with spaces missing: C:\Program Files\dotnet' }

# 2. Missing required executable throws actionable error
$threw = $false
try {
    $null = New-DeterministicVerificationPath -OriginalPath 'C:\Windows\System32' -CargoBin 'C:\NonExistent\CargoBin'
} catch {
    if ($_.Exception.Message -match "Required tool 'cargo.exe' could not be resolved") {
        $threw = $true
    }
}
if (-not $threw) { throw 'Expected actionable error when cargo.exe is missing' }

# 3. Parent process PATH is unmodified
if ($env:PATH -ne $beforePath) { throw 'Parent process PATH was unexpectedly modified' }

# 4. vcvarsall.bat initializes cleanly with constructed PATH despite long parent PATH
$vcvars = 'C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvarsall.bat'
if (Test-Path -LiteralPath $vcvars -PathType Leaf) {
    $psi = [Diagnostics.ProcessStartInfo]::new("$env:SystemRoot\System32\cmd.exe")
    $psi.UseShellExecute = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Environment['PATH'] = $det.Path
    $psi.Arguments = '/d /c call "' + $vcvars + '" amd64 10.0.26100.0 -vcvars_ver=14.44 && where cargo && where dotnet && where link'
    $proc = [Diagnostics.Process]::Start($psi)
    $out = $proc.StandardOutput.ReadToEnd()
    $err = $proc.StandardError.ReadToEnd()
    $proc.WaitForExit()
    $exit = $proc.ExitCode
    $proc.Dispose()
    if ($exit -ne 0) { throw "vcvarsall.bat failed with exit $exit`: $out $err" }
    if (-not ($out -match 'cargo\.exe') -or -not ($out -match 'dotnet\.exe') -or -not ($out -match 'link\.exe')) {
        throw "Expected cargo.exe, dotnet.exe, and link.exe on initialized PATH, got: $out"
    }
}

Write-Host "PASS verify-env.ps1 tests (original=$($det.OriginalLength) -> constructed=$($det.ConstructedLength) chars, $($det.EntryCount) entries)."
