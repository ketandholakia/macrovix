#Requires -Version 7.5
# Drives the single authorized read-only native handshake. Operator run only; never
# invoked by ordinary verification. No retry: one invocation, one activation attempt.
param(
    [int]$ExpectedPid = 0,
    [string]$EvidenceDirectory = ''
)
$ErrorActionPreference = 'Stop'
$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $repo
try {
    $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
    if (-not $EvidenceDirectory) {
        $EvidenceDirectory = Join-Path $env:TEMP "macrovix-native-handshake-$stamp"
    }
    if (Test-Path $EvidenceDirectory) { throw 'Evidence directory already exists; do not reuse or retry a handshake.' }
    New-Item -ItemType Directory -Path $EvidenceDirectory | Out-Null
    $raw = Join-Path $EvidenceDirectory 'raw'
    New-Item -ItemType Directory -Path $raw | Out-Null

    # Gate 1: artifact hashes.
    $host_exe = Join-Path $repo 'native/src/MacroVix.Bridge/bin/Debug/net10.0-windows/MacroVix.Bridge.exe'
    if (-not (Test-Path $host_exe)) { throw 'Build the locked .NET solution first (dotnet build native/MacroVix.sln).' }
    $hashes = @{
        nativeHost = (Get-FileHash $host_exe -Algorithm SHA256).Hash
        corelExecutable = $null
        gms = $null
    }
    "native-host-sha256=$($hashes.nativeHost)" | Out-File (Join-Path $raw 'hashes.txt')

    # Gate 2: registration and installed executable verification.
    $registration = Get-ItemProperty 'Registry::HKEY_CLASSES_ROOT\CorelDRAW.Application.23\CLSID' -ErrorAction Stop
    $clsid = $registration.'(default)'
    $server = (Get-ItemProperty "Registry::HKEY_CLASSES_ROOT\CLSID\$clsid\LocalServer32").'(default)'
    $corelExe = $server.Trim().Trim('"').Split('"')[0]
    if (-not (Test-Path $corelExe)) { throw "Registered executable not found: $corelExe" }
    $hashes.corelExecutable = (Get-FileHash $corelExe -Algorithm SHA256).Hash
    $version = (Get-Item $corelExe).VersionInfo.ProductVersion
    if ($version -ne '23.5.0.506') { throw "Unexpected build $version; the qualified baseline is 23.5.0.506." }
    "corel-exe=$corelExe build=$version sha256=$($hashes.corelExecutable)" | Out-File (Join-Path $raw 'hashes.txt') -Append

    # Gate 3: process census and selection.
    $processes = Get-CimInstance Win32_Process -Filter "Name = 'CorelDRW.exe'"
    if (-not $processes) { throw 'No running CorelDRAW process. Start the laboratory instance and run again.' }
    if (@($processes).Count -ne 1) { throw 'Ambiguous census: more than one CorelDRAW process is running.' }
    $target = @($processes)[0]
    if ($ExpectedPid -and $target.ProcessId -ne $ExpectedPid) {
        throw "The intended process (PID $ExpectedPid) is absent; the running PID is $($target.ProcessId). Operator action required."
    }
    $creation = $target.CreationDate.ToUniversalTime().ToString('o')
    $owner = Get-CimInstance Win32_Process -Filter "ProcessId = $($target.ProcessId)" | Invoke-CimMethod -MethodName GetOwner
    $census = [ordered]@{
        pid = $target.ProcessId
        creationUtc = $creation
        executable = $target.ExecutablePath
        user = "$($env:USERDOMAIN)\$owner.User"
        session = $target.SessionId
    }
    $census | ConvertTo-Json | Out-File (Join-Path $raw 'census-before.json')
    "target-pid=$($census.pid) created=$($census.creationUtc) user=$($census.user)" | Out-File (Join-Path $raw 'summary.txt')

    # Gate 4: laboratory GMS digest before the handshake.
    $gms = Join-Path $env:APPDATA 'Corel\CorelDRAW Graphics Suite 2021\Draw\GMS\MacroVixPhase00Lab.gms'
    if (Test-Path $gms) {
        $hashes.gms = (Get-FileHash $gms -Algorithm SHA256).Hash
        "gms-before-sha256=$($hashes.gms)" | Out-File (Join-Path $raw 'hashes.txt') -Append
    }

    # Gate 5: explicit environment authorization for exactly this invocation.
    $evidenceFile = Join-Path $raw 'handshake.json'
    $env:MACROVIX_AUTHORIZED_NATIVE_HANDSHAKE = '1'
    $env:MACROVIX_HANDSHAKE_EVIDENCE = $evidenceFile
    $env:Path = "$(Join-Path $HOME '.cargo/bin');$env:PATH"
    cargo test --locked -p macrovix-ipc-client --lib -- --ignored --test-threads=1 authorized_native_read_only_handshake
    if ($LASTEXITCODE -ne 0) { throw "The authorized handshake test exited $LASTEXITCODE. No retry is permitted." }
    Remove-Item Env:MACROVIX_AUTHORIZED_NATIVE_HANDSHAKE, Env:MACROVIX_HANDSHAKE_EVIDENCE

    # Post-gates: census, GMS digest and artifact hashes must be unchanged.
    $after = Get-CimInstance Win32_Process -Filter "Name = 'CorelDRW.exe'"
    if (@($after).Count -ne 1 -or @($after)[0].ProcessId -ne $census.pid) { throw 'Post-handshake census changed.' }
    $afterCreation = @($after)[0].CreationDate.ToUniversalTime().ToString('o')
    if ($afterCreation -ne $census.creationUtc) { throw 'The CorelDRAW process creation time changed.' }
    $censusAfter = [ordered]@{ pid = @($after)[0].ProcessId; creationUtc = $afterCreation }
    $censusAfter | ConvertTo-Json | Out-File (Join-Path $raw 'census-after.json')
    if (Test-Path $gms) {
        $afterGms = (Get-FileHash $gms -Algorithm SHA256).Hash
        "gms-after-sha256=$afterGms" | Out-File (Join-Path $raw 'hashes.txt') -Append
        if ($afterGms -ne $hashes.gms) { throw 'The laboratory GMS digest changed.' }
    }
    $afterHostHash = (Get-FileHash $host_exe -Algorithm SHA256).Hash
    if ($afterHostHash -ne $hashes.nativeHost) { throw 'The native host artifact changed during the handshake.' }

    # Copy the evidence into the repository evidence folder (no secrets are present).
    $evidenceRepo = Join-Path $repo 'docs/evidence'
    Copy-Item (Join-Path $raw 'handshake.json') (Join-Path $evidenceRepo "native-handshake-$stamp.json")
    Copy-Item (Join-Path $raw 'census-before.json') (Join-Path $evidenceRepo "native-handshake-$stamp-census-before.json")
    Copy-Item (Join-Path $raw 'census-after.json') (Join-Path $evidenceRepo "native-handshake-$stamp-census-after.json")
    Copy-Item (Join-Path $raw 'hashes.txt') (Join-Path $evidenceRepo "native-handshake-$stamp-hashes.txt")
    Copy-Item (Join-Path $raw 'summary.txt') (Join-Path $evidenceRepo "native-handshake-$stamp-summary.txt")
    "evidence=copied to docs/evidence with stamp $stamp"
    'PASS single authorized read-only native handshake with unchanged census, GMS and artifacts.'
}
finally {
    Remove-Item Env:MACROVIX_AUTHORIZED_NATIVE_HANDSHAKE, Env:MACROVIX_HANDSHAKE_EVIDENCE -ErrorAction SilentlyContinue
    Pop-Location
}
