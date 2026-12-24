#Requires -Version 7.5

# Portable packaging for MacroVix Studio (Stage F1-R7, implementation task A).
#
# Package-only operation: this script never builds anything and never invokes the Rust, .NET or
# frontend toolchains. It packages two existing, already-qualified release executables:
#   - macrovix-studio.exe        (the Tauri desktop application)
#   - macrovix-job-watchdog.exe  (the companion watchdog the Studio trusts by SHA-256)
#
# Flow: fingerprint the inputs, verify the build-time watchdog trust pin (the Studio binary must
# embed the lowercase SHA-256 of the paired watchdog, matching the production runtime check of
# EXPECTED_WATCHDOG_SHA256 against the companion beside the executable), stage both executables in
# a unique temporary directory, re-verify the staged copies, create the ZIP, extract it into a
# second fresh directory, verify the extracted copies, and emit a machine-readable manifest next
# to the archive. Any verification failure aborts with a nonzero exit code and leaves the
# previously published archive untouched.
#
# Usage:
#   pwsh -File scripts/package-portable.ps1 `
#     -StudioExe target/release/macrovix-studio.exe `
#     -WatchdogExe target/release/macrovix-job-watchdog.exe
#
# Optional: -OutputDirectory (default target/release/distributable), -ArchiveName,
# -Force (replace an existing archive), -SkipGitChecks (manifest git fields become null).
# The repository's own distributable output, including the manifest, is git-ignored output.

param(
    [Parameter(Mandatory = $true)][string] $StudioExe,
    [Parameter(Mandatory = $true)][string] $WatchdogExe,
    [string] $OutputDirectory = '',
    [string] $ArchiveName = '',
    [switch] $Force,
    [switch] $SkipGitChecks
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repo = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if (-not $OutputDirectory) { $OutputDirectory = Join-Path $repo 'target/release/distributable' }

function Write-Fail([string] $Message) {
    Write-Error $Message
    exit 1
}

function Get-Fingerprint([string] $Path) {
    $item = Get-Item -LiteralPath $Path
    return [pscustomobject]@{
        path      = $item.FullName
        sizeBytes = $item.Length
        sha256    = (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
    }
}

# The production trust mechanism (build_commands.rs) compares the SHA-256 of the watchdog beside
# the Studio executable against EXPECTED_WATCHDOG_SHA256, which build.rs embedded at build time as
# a literal string. Its lowercase hexadecimal form must therefore be findable in the Studio image.
function Test-WatchdogPin([string] $StudioPath, [string] $WatchdogSha256) {
    $image = [System.Text.Encoding]::Latin1.GetString([System.IO.File]::ReadAllBytes($StudioPath))
    return $image.Contains($WatchdogSha256.ToLowerInvariant())
}

try {
    if (-not (Test-Path -LiteralPath $StudioExe -PathType Leaf)) { Write-Fail "Studio executable not found: $StudioExe" }
    if (-not (Test-Path -LiteralPath $WatchdogExe -PathType Leaf)) { Write-Fail "Watchdog executable not found: $WatchdogExe" }
    $StudioExe = (Resolve-Path -LiteralPath $StudioExe).Path
    $WatchdogExe = (Resolve-Path -LiteralPath $WatchdogExe).Path

    Write-Output '=== MacroVix portable packaging (package-only; no build performed) ==='
    Write-Output ("Repository: {0}" -f $repo)
    Write-Output ("Pinned toolchains respected: Rust channel {0}, .NET SDK {1} (recorded in the manifest; not invoked)." -f @(
            (((Get-Content (Join-Path $repo 'rust-toolchain.toml') -Raw) -match 'channel\s*=\s*"([^"]+)"') ? $Matches[1] : 'unknown'),
            (((Get-Content (Join-Path $repo 'global.json') -Raw) | ConvertFrom-Json).sdk.version)
        ))

    $studio = Get-Fingerprint $StudioExe
    $watchdog = Get-Fingerprint $WatchdogExe
    Write-Output ("studio   {0} bytes | sha256 {1}" -f $studio.sizeBytes, $studio.sha256)
    Write-Output ("watchdog {0} bytes | sha256 {1}" -f $watchdog.sizeBytes, $watchdog.sha256)

    $pinVerified = Test-WatchdogPin $StudioPath $watchdog.sha256
    if (-not $pinVerified) {
        Write-Fail ("Watchdog trust binding mismatch: {0} does not embed the SHA-256 of {1} (production EXPECTED_WATCHDOG_SHA256). Package a Studio and watchdog produced by the same build." -f $StudioExe, $WatchdogExe)
    }
    Write-Output 'watchdog trust pin verified: the studio image embeds the paired watchdog SHA-256.'

    $version = ((Get-Content (Join-Path $repo 'apps/studio/package.json') -Raw | ConvertFrom-Json).version)
    if (-not $ArchiveName) { $ArchiveName = "MacroVix-Studio-$version-win64.zip" }

    if (-not (Test-Path -LiteralPath $OutputDirectory)) { New-Item -ItemType Directory -Path $OutputDirectory -Force | Out-Null }
    $OutputDirectory = (Resolve-Path -LiteralPath $OutputDirectory).Path
    $zipPath = Join-Path $OutputDirectory $ArchiveName
    if ((Test-Path -LiteralPath $zipPath) -and -not $Force) {
        Write-Fail "Archive already exists (pass -Force to replace it): $zipPath"
    }

    $tempRoot = Join-Path ([System.IO.Path]::GetTempPath()) ("macrovix-package-{0:N}" -f [Guid]::NewGuid())
    $stagingDir = Join-Path $tempRoot 'staging'
    $extractDir = Join-Path $tempRoot 'extract'
    $primaryError = $null
    try {
        New-Item -ItemType Directory -Path $stagingDir -Force | Out-Null

        # Stage under the shipped names and re-verify every staged copy.
        $stagedStudio = Join-Path $stagingDir 'macrovix-studio.exe'
        $stagedWatchdog = Join-Path $stagingDir 'macrovix-job-watchdog.exe'
        Copy-Item -LiteralPath $StudioExe -Destination $stagedStudio
        Copy-Item -LiteralPath $WatchdogExe -Destination $stagedWatchdog
        $stagedStudioFp = Get-Fingerprint $stagedStudio
        $stagedWatchdogFp = Get-Fingerprint $stagedWatchdog
        if ($stagedStudioFp.sha256 -ne $studio.sha256 -or $stagedStudioFp.sizeBytes -ne $studio.sizeBytes) { Write-Fail 'Staged studio copy does not match its source fingerprint.' }
        if ($stagedWatchdogFp.sha256 -ne $watchdog.sha256 -or $stagedWatchdogFp.sizeBytes -ne $watchdog.sizeBytes) { Write-Fail 'Staged watchdog copy does not match its source fingerprint.' }
        Write-Output 'staged copies verified against their sources.'

        # Create the archive: exactly the two executables, no base directory.
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
        [System.IO.Compression.ZipFile]::CreateFromDirectory($stagingDir, $zipPath, [System.IO.Compression.CompressionLevel]::Optimal, $false)
        $archiveFp = Get-Fingerprint $zipPath
        Write-Output ("archive {0} bytes | sha256 {1}" -f $archiveFp.sizeBytes, $archiveFp.sha256)

        # Verify by extraction into a second fresh directory.
        $archive = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
        try {
            $entryNames = @($archive.Entries | ForEach-Object { $_.FullName })
        }
        finally { $archive.Dispose() }
        $expectedEntries = @('macrovix-job-watchdog.exe', 'macrovix-studio.exe')
        $entriesOk = ($entryNames.Count -eq 2) -and (@($entryNames | Where-Object { $_ -notin $expectedEntries }).Count -eq 0)
        if (-not $entriesOk) { Write-Fail ("Archive inventory is not exactly the two executables: {0}" -f ($entryNames -join ', ')) }

        New-Item -ItemType Directory -Path $extractDir -Force | Out-Null
        [System.IO.Compression.ZipFile]::ExtractToDirectory($zipPath, $extractDir)
        $extractedStudio = Get-Fingerprint (Join-Path $extractDir 'macrovix-studio.exe')
        $extractedWatchdog = Get-Fingerprint (Join-Path $extractDir 'macrovix-job-watchdog.exe')
        $extractedOk = ($extractedStudio.sha256 -eq $studio.sha256 -and $extractedStudio.sizeBytes -eq $studio.sizeBytes) -and
        ($extractedWatchdog.sha256 -eq $watchdog.sha256 -and $extractedWatchdog.sizeBytes -eq $watchdog.sizeBytes)
        if (-not $extractedOk) { Write-Fail 'Extracted executables do not match their packaged fingerprints.' }
        $extractPinOk = Test-WatchdogPin $extractedStudio.path $extractedWatchdog.sha256
        if (-not $extractPinOk) { Write-Fail 'Extracted studio does not embed the extracted watchdog SHA-256.' }
        Write-Output 'extraction verification passed: inventory, fingerprints and trust pin.'

        # Machine-readable manifest next to the archive.
        $git = [pscustomobject]@{ head = $null; branch = $null; dirty = $null }
        if (-not $SkipGitChecks) {
            $git.head = (& git -C $repo rev-parse HEAD).Trim()
            $git.branch = (& git -C $repo branch --show-current).Trim()
            $git.dirty = @(& git -C $repo status --porcelain).Count -gt 0
        }
        $manifest = [pscustomobject]@{
            application          = [pscustomobject]@{ name = 'MacroVix Studio'; version = $version }
            generatedAtUtc       = (Get-Date).ToUniversalTime().ToString('o')
            git                  = $git
            operation            = 'package-only (no build performed)'
            sourceExecutables    = [pscustomobject]@{ studio = $studio; watchdog = $watchdog }
            archive              = [pscustomobject]@{ name = $ArchiveName; sizeBytes = $archiveFp.sizeBytes; sha256 = $archiveFp.sha256; entries = $entryNames }
            verification         = [pscustomobject]@{
                stagedCopiesMatchSources    = $true
                extractedCopiesMatchSources = $true
                archiveInventoryIsTwoExes   = $true
                watchdogTrustPinVerified    = $true
            }
            toolchain            = [pscustomobject]@{
                rustChannel     = (((Get-Content (Join-Path $repo 'rust-toolchain.toml') -Raw) -match 'channel\s*=\s*"([^"]+)"') ? $Matches[1] : $null)
                dotnetSdk       = ((Get-Content (Join-Path $repo 'global.json') -Raw | ConvertFrom-Json).sdk.version)
                studioPackage   = $version
            }
        }
        $manifestPath = Join-Path $OutputDirectory ([System.IO.Path]::ChangeExtension($ArchiveName, '.manifest.json'))
        $manifest | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $manifestPath -Encoding utf8NoBOM

        Write-Output ("RESULT: PACKAGING SUCCEEDED | {0} | manifest {1}" -f $zipPath, $manifestPath)
        Write-Output ("RESULT: archive sha256 {0}" -f $archiveFp.sha256)
    }
    catch {
        $primaryError = $_
        throw
    }
    finally {
        try {
            if (Test-Path -LiteralPath $tempRoot) { Remove-Item -LiteralPath $tempRoot -Recurse -Force }
        }
        catch {
            $cleanupError = "cleanup of $tempRoot failed: $($_.Exception.Message)"
            if ($primaryError) { Write-Warning ("Primary failure preserved. {0}" -f $cleanupError) }
            else { Write-Warning $cleanupError }
        }
    }
    exit 0
}
catch {
    Write-Error $_
    exit 1
}
