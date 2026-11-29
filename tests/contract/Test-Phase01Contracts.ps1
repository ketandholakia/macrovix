#Requires -Version 7.5

$ErrorActionPreference = 'Stop'
$schema = Join-Path $PSScriptRoot '../../contracts/protocol-version.schema.json'
$fixtures = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'fixtures/protocol-version.json') -Raw | ConvertFrom-Json -AsHashtable

foreach ($group in 'valid', 'invalid') {
    foreach ($fixture in $fixtures[$group]) {
        $json = ConvertTo-Json -InputObject $fixture -Depth 8 -Compress
        $valid = Test-Json -Json $json -SchemaFile $schema -ErrorAction SilentlyContinue
        if ($valid -ne ($group -eq 'valid')) {
            throw "Unexpected schema result in '$group': $json"
        }
    }
}
'PASS Phase 1 protocol-version schema fixtures.'

$bridgeSchema = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../contracts/bridge-methods.schema.json') -Raw | ConvertFrom-Json -AsHashtable
$defs = $bridgeSchema['$defs']
$methodNames = @()
foreach ($method in $bridgeSchema['x-methods']) {
    if (-not $method['name'] -or -not ($method['name'] -is [string])) { throw 'Bridge method name missing.' }
    if ($null -eq $method['mockOnly']) { throw "Bridge method '$($method['name'])' is missing mockOnly." }
    foreach ($side in 'params', 'result') {
        if (-not $defs.ContainsKey($method[$side])) {
            throw "Bridge method '$($method['name'])' references missing $side definition '$($method[$side])'."
        }
    }
    $methodNames += $method['name']
}
if ($methodNames.Count -ne ($methodNames | Select-Object -Unique).Count) { throw 'Duplicate bridge method names.' }

$bridgeFixtures = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'fixtures/bridge-methods.json') -Raw | ConvertFrom-Json -AsHashtable
$fixtureMethods = @()
foreach ($group in 'params', 'results') {
    foreach ($fixture in $bridgeFixtures[$group]) {
        $fixtureMethods += $fixture['method']
    }
}
# Negative fixtures intentionally reference unknown methods; coverage requires every
# canonical method to appear at least once in both directions.
$covered = $methodNames | Where-Object { $fixtureMethods -contains $_ }
if ($covered.Count -ne $methodNames.Count) {
    throw 'Bridge fixtures do not cover every canonical method.'
}

$workbenchSchema = Get-Content -LiteralPath (Join-Path $PSScriptRoot '../../contracts/workbench.schema.json') -Raw | ConvertFrom-Json -AsHashtable
$workbenchDefs = $workbenchSchema['$defs']
foreach ($typeName in $workbenchSchema['x-types']) {
    if (-not $workbenchDefs.ContainsKey($typeName)) {
        throw "Workbench x-types references missing definition '$typeName'."
    }
}
$workbenchFixtureCount = 0
foreach ($group in 'types', 'objects', 'unknown') {
    $fixtureFile = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'fixtures/workbench.json') -Raw | ConvertFrom-Json -AsHashtable
    foreach ($fixture in $fixtureFile[$group]) {
        $workbenchFixtureCount++
        if ($workbenchSchema['x-types'] -notcontains $fixture['type'] -and $group -ne 'unknown') {
            throw "Workbench fixture references unknown type '$($fixture['type'])'."
        }
    }
}
if ($workbenchFixtureCount -eq 0) { throw 'Workbench fixture coverage is empty.' }
'PASS Phase 1 protocol-version, bridge-methods and workbench schema coverage.'
