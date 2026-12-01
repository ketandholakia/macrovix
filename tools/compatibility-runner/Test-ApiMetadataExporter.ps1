#Requires -Version 7.5
param(
    [switch] $Worker
)

$ErrorActionPreference = 'Stop'
if (-not $Worker) {
    # Descriptor marshaling is native-memory-sensitive by definition. Run only
    # the disposable synthetic fixture exercise in a child PowerShell process
    # so an access violation cannot kill the caller or the Studio test runner.
    $childPwsh = Join-Path $PSHOME 'pwsh.exe'
    & $childPwsh -NoProfile -File $PSCommandPath -Worker
    if ($LASTEXITCODE -ne 0) {
        throw "The isolated synthetic metadata worker failed with exit $LASTEXITCODE."
    }
    exit 0
}
if (-not $IsWindows -or -not [Environment]::Is64BitProcess) {
    throw 'Run the offline metadata exporter regression test in 64-bit PowerShell on Windows.'
}

$repo = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$exporterPath = Join-Path $PSScriptRoot 'Export-ApiMetadata.ps1'
$exporterSource = Get-Content -LiteralPath $exporterPath -Raw
$sourceMatch = [regex]::Match($exporterSource, "(?s)Add-Type -TypeDefinition @'\r?\n(.*?)\r?\n'@")
if (-not $sourceMatch.Success) { throw 'Could not locate the checked-in exporter C# source.' }
Add-Type -TypeDefinition $sourceMatch.Groups[1].Value

$goldenPath = Join-Path $repo 'contracts/api-metadata-canonical-golden.json'
$goldenRaw = Get-Content -LiteralPath $goldenPath -Raw
$golden = $goldenRaw | ConvertFrom-Json
$canonical = [MacroVix.Metadata.ApiMetadataExporter]::CanonicalizeTypesForTests($goldenRaw)
$canonicalBytes = [System.Text.Encoding]::UTF8.GetBytes($canonical)
$expectedBytes = [System.Text.Encoding]::UTF8.GetBytes($golden.canonicalTypesJson)
if ([Convert]::ToHexString($canonicalBytes) -cne [Convert]::ToHexString($expectedBytes)) {
    throw 'C# exporter canonical bytes differ from the shared Rust/C# golden fixture.'
}
$canonicalHash = [Convert]::ToHexString(
    [System.Security.Cryptography.SHA256]::HashData($canonicalBytes)).ToLowerInvariant()
if ($canonicalHash -ne $golden.sha256) {
    throw "C# exporter canonical hash differs from the shared golden fixture: $canonicalHash"
}
Write-Host "PASS shared canonical bytes and SHA-256: $canonicalHash"
$hrefProbe = [MacroVix.Metadata.ApiMetadataExporter]::DecodeHRefTypeForTests([long]0x12345678)
if ($hrefProbe -ne 0x12345678) {
    throw "The 64-bit HREFTYPE union scalar was decoded incorrectly: $hrefProbe"
}
$highBitHrefProbe = [MacroVix.Metadata.ApiMetadataExporter]::DecodeHRefTypeForTests([long]0xFEDCBA98)
if ($highBitHrefProbe -ne -19088744) {
    throw "The unsigned HREFTYPE bit pattern was not preserved through the COM int representation: $highBitHrefProbe"
}
Write-Host 'PASS x64 HREFTYPE union decoding uses a scalar, not a pointer dereference'

$sdk = '10.0.26100.0'
$midl = Join-Path ${env:ProgramFiles(x86)} "Windows Kits/10/bin/$sdk/x64/midl.exe"
if (-not (Test-Path -LiteralPath $midl -PathType Leaf)) {
    throw "The pinned Windows SDK MIDL compiler is missing: $midl"
}

$work = Join-Path $env:LOCALAPPDATA ("Temp/opencode/macrovix-midl-metadata-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $work -Force | Out-Null
$idl = Join-Path $work 'SyntheticMetadata.idl'
$tlb = Join-Path $work 'SyntheticMetadata.tlb'
$emptyIdl = Join-Path $work 'SyntheticEmptyMetadata.idl'
$emptyTlb = Join-Path $work 'SyntheticEmptyMetadata.tlb'

$existingOutput = Join-Path $work 'existing-output.json'
$existingStage = Join-Path $work 'existing-stage.json'
[System.IO.File]::WriteAllText($existingOutput, 'preserve')
[System.IO.File]::WriteAllText($existingStage, 'replace')
$overwriteRefused = $false
try {
    [MacroVix.Metadata.ApiMetadataExporter]::MoveStagedOutput($existingStage, $existingOutput)
}
catch [System.IO.IOException] {
    $overwriteRefused = $true
}
if (-not $overwriteRefused -or
    [System.IO.File]::ReadAllText($existingOutput) -cne 'preserve' -or
    -not (Test-Path -LiteralPath $existingStage)) {
    throw 'Staged output promotion overwrote or consumed an existing destination.'
}
$newOutput = Join-Path $work 'new-output.json'
$newStage = Join-Path $work 'new-stage.json'
[System.IO.File]::WriteAllText($newStage, 'new-output')
[MacroVix.Metadata.ApiMetadataExporter]::MoveStagedOutput($newStage, $newOutput)
if ([System.IO.File]::ReadAllText($newOutput) -cne 'new-output' -or
    (Test-Path -LiteralPath $newStage)) {
    throw 'Staged output promotion did not atomically install a new destination.'
}
Write-Host 'PASS staged metadata output refuses overwrite and installs new paths'

$idlText = @'
import "oaidl.idl";
import "ocidl.idl";

typedef enum FixtureMode
{
    FixtureModeDefault = 0,
    FixtureModeAdvanced = 1
} FixtureMode;

[
    object,
    uuid(5B1E2F71-8B89-4B51-9B69-2F48D55B01A1),
    dual,
    oleautomation,
    pointer_default(unique)
]
interface IFixtureMetadata : IDispatch
{
    [id(1), propget]
    HRESULT Caption([out, retval] BSTR *value);

    [id(2)]
    HRESULT Add([in] LONG left, [in] LONG right, [out, retval] LONG *result);

    [id(3)]
    HRESULT SetMode([in] FixtureMode mode);

    [id(4)]
    HRESULT SetOptional([in, optional] LONG *value);

    [id(5)]
    HRESULT EchoValues([in] SAFEARRAY(BSTR) *values);
};

[
    uuid(793C7753-4DBA-4D59-8A3C-C7048611F7A1),
    version(1.0)
]
library SyntheticMetadata
{
    importlib("stdole2.tlb");
    [uuid(8DFD85B3-57D2-4478-A3E0-11A64E89A921)]
    coclass FixtureMetadata
    {
        [default] interface IFixtureMetadata;
    };
};
'@
Set-Content -LiteralPath $idl -Value $idlText -Encoding ascii
Set-Content -LiteralPath $emptyIdl -Value @'
[
    uuid(3C48D40A-5734-4579-A26B-8AF4C3A51811),
    version(1.0)
]
library SyntheticEmptyMetadata
{
    typedef enum SyntheticOnlyEnum
    {
        SyntheticOnlyValue = 1
    } SyntheticOnlyEnum;
};
'@ -Encoding ascii

$include = Join-Path ${env:ProgramFiles(x86)} "Windows Kits/10/Include/$sdk/um"
$midlExit = 0
Push-Location $work
try {
    & $midl /nologo /env x64 /I $include /tlb $tlb $idl
    $midlExit = $LASTEXITCODE
    if ($midlExit -eq 0) {
        & $midl /nologo /env x64 /I $include /tlb $emptyTlb $emptyIdl
        $midlExit = $LASTEXITCODE
    }
}
finally {
    Pop-Location
}
if ($midlExit -ne 0 -or
    -not (Test-Path -LiteralPath $tlb -PathType Leaf) -or
    -not (Test-Path -LiteralPath $emptyTlb -PathType Leaf)) {
    throw "MIDL failed to produce the synthetic type library (exit $midlExit)."
}

$diagnosticsPath = Join-Path $work 'synthetic-descriptor-diagnostics.log'
[MacroVix.Metadata.ApiMetadataExporter]::ConfigureDiagnostics($diagnosticsPath)
try {
    $json = [MacroVix.Metadata.ApiMetadataExporter]::ExportSyntheticForTests($tlb)
}
finally {
    [MacroVix.Metadata.ApiMetadataExporter]::CloseDiagnostics()
}
$stats = [MacroVix.Metadata.ApiMetadataExporter]::LastStatistics
if ($stats -notmatch 'functionDescriptors=(\d+)' -or [int]$Matches[1] -lt 5) {
    throw "Synthetic function descriptor count was not recorded correctly: $stats"
}
if ($stats -notmatch 'members=(\d+)' -or [int]$Matches[1] -lt 5) {
    throw "Synthetic published member count was not recorded correctly: $stats"
}
foreach ($expected in @(
    'typeAttr=',
    'funcDesc=12/12',
    'varDesc=2/2',
    'libAttr=1/1',
    'membersExcluded=7',
    'membersExcludedRestricted=7',
    'parametersDescribed=5',
    'returnsDescribed=5',
    'refTypeInfo=3/3',
    'typeInfo=3/3',
    'typeLib=1/1'
)) {
    if ($stats -notmatch [regex]::Escape($expected)) {
        throw "Synthetic descriptor accounting did not include '$expected': $stats"
    }
}
$balanced = [regex]::Match($stats, 'refTypeInfo=(\d+)/(\d+)')
if (-not $balanced.Success -or $balanced.Groups[1].Value -ne $balanced.Groups[2].Value) {
    throw "Referenced ITypeInfo ownership was not balanced: $stats"
}
$typeAttributes = [regex]::Match($stats, 'typeAttr=(\d+)/(\d+)')
if (-not $typeAttributes.Success -or $typeAttributes.Groups[1].Value -ne $typeAttributes.Groups[2].Value) {
    throw "TYPEATTR ownership was not balanced: $stats"
}
$trace = Get-Content -LiteralPath $diagnosticsPath -Raw
foreach ($checkpoint in @('decode_typedesc', 'resolve_user_defined', 'release_type_info')) {
    if (-not $trace.Contains("stage=$checkpoint")) {
        throw "Synthetic crash diagnostics omitted checkpoint '$checkpoint'."
    }
}
$dataset = $json | ConvertFrom-Json
$interface = $dataset.types | Where-Object name -eq 'IFixtureMetadata' | Select-Object -First 1
$publishedTypes = @($dataset.types).Count
$publishedMembers = @($dataset.types | ForEach-Object { $_.members }).Count
$publishedParameters = @($dataset.types | ForEach-Object { $_.members } |
    ForEach-Object { $_.parameters }).Count
$publishedReturns = @($dataset.types | ForEach-Object { $_.members } |
    Where-Object { $_.returnType.kind -ne 'unavailable' }).Count
$publishedRelationships = @($dataset.types | ForEach-Object { $_.implements }).Count
if ($publishedTypes -lt 3 -or $publishedMembers -ne 5 -or
    $publishedParameters -ne 5 -or $publishedReturns -ne 5 -or
    $publishedRelationships -ne 2) {
    throw "Synthetic published aggregate counts were inconsistent: types=$publishedTypes members=$publishedMembers parameters=$publishedParameters returns=$publishedReturns relationships=$publishedRelationships"
}
if (-not $interface -or $interface.members.Count -lt 2) {
    throw 'The synthetic dual interface did not yield its native function descriptors.'
}
if (-not ($interface.members | Where-Object {
    $_.name -eq 'Add' -and $_.descriptorStatus -eq 'available' -and
    $_.parameterCount -eq 2 -and $_.parameters.Count -eq 2 -and
    $_.returnType.kind -eq 'primitive' -and $_.returnType.value -eq 'Long'
})) {
    throw 'The synthetic Add descriptor lost its parameters or return type.'
}
if (-not ($interface.members | Where-Object {
    $_.name -eq 'Caption' -and $_.invocation -eq 'property-get' -and
    $_.returnType.kind -eq 'primitive' -and $_.returnType.value -eq 'String'
})) {
    throw 'The synthetic property descriptor was not decoded correctly.'
}
if (-not ($interface.members | Where-Object {
    $_.name -eq 'SetMode' -and $_.parameters[0].typeDescriptor.kind -eq 'user-defined' -and
    $_.parameters[0].typeDescriptor.value -eq 'FixtureMode'
})) {
    throw 'The synthetic user-defined enum parameter was not resolved from its 32-bit HREFTYPE.'
}
if (-not ($interface.members | Where-Object {
    $_.name -eq 'SetOptional' -and $_.parameters[0].typeDescriptor.kind -eq 'pointer' -and
    $_.parameters[0].optional -eq $true
})) {
    throw 'The nested pointer or optional parameter descriptor was not decoded.'
}
if (-not ($interface.members | Where-Object {
    $_.name -eq 'EchoValues' -and $_.parameters[0].typeDescriptor.kind -eq 'pointer' -and
    $_.parameters[0].typeDescriptor.value.kind -eq 'array'
})) {
    throw 'The SAFEARRAY and pointer descriptor nesting was not decoded.'
}
Write-Host "PASS synthetic MIDL typelib descriptor extraction: $stats"

try {
    [void][MacroVix.Metadata.ApiMetadataExporter]::ExportSyntheticForTests($emptyTlb)
    throw 'The enum-only fixture incorrectly reported successful member extraction.'
}
catch [System.Management.Automation.MethodInvocationException] {
    if ($_.Exception.InnerException.Message -notmatch 'no callable member descriptors') { throw }
    if ([MacroVix.Metadata.ApiMetadataExporter]::LastStatistics) {
        throw 'The rejected incomplete fixture left successful extraction counters.'
    }
    Write-Host 'PASS enum-only extraction is rejected as incomplete'
}
