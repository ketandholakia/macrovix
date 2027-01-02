#Requires -Version 7.5

$ErrorActionPreference = 'Stop'
$schema = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../contracts/package.schema.json') -Raw | ConvertFrom-Json -AsHashtable
$defs = $schema['$defs']
$typeNames = @()
foreach ($typeName in $schema['x-types']) {
    if (-not $typeName -or -not ($typeName -is [string])) { throw 'Package x-types entry is missing or not a string.' }
    if (-not $defs.ContainsKey($typeName)) { throw "Package x-types references missing definition '$typeName'." }
    $typeNames += $typeName
}
if ($typeNames.Count -ne ($typeNames | Select-Object -Unique).Count) { throw 'Duplicate package type names.' }
if ($typeNames.Count -ne $defs.Keys.Count) { throw 'Package schema has definitions outside x-types.' }

$fixtures = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'fixtures/package.json') -Raw | ConvertFrom-Json -AsHashtable
$covered = 0
foreach ($group in 'types', 'objects', 'unknown') {
    foreach ($fixture in $fixtures[$group]) {
        $covered++
        $typeName = $fixture['type']
        if ($group -ne 'unknown' -and $typeNames -notcontains $typeName) {
            throw "Package fixture references unknown type '$typeName'."
        }
        # Validate the fixture value against exactly one definition of the
        # canonical schema, so JSON Schema (here), TypeScript, Rust, and C#
        # validators all judge the same fixtures.
        $perType = [ordered]@{
            '$schema' = 'https://json-schema.org/draft/2020-12/schema'
            '$ref'    = "#/`$defs/$typeName"
            '$defs'   = $defs
        }
        $json = ConvertTo-Json -InputObject $fixture['value'] -Depth 12 -Compress
        $perTypeJson = ConvertTo-Json -InputObject $perType -Depth 12
        $valid = Test-Json -Json $json -Schema $perTypeJson -ErrorAction SilentlyContinue
        if ($valid -ne ($fixture['accept'] -eq $true)) {
            throw "Unexpected package.schema.json result for '$typeName': $json"
        }
    }
}
if ($covered -eq 0) { throw 'Package fixture coverage is empty.' }
'PASS Phase 7 package schema fixtures.'
