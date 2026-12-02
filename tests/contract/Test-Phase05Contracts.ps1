#Requires -Version 7.5

$ErrorActionPreference = 'Stop'
$schema = Join-Path $PSScriptRoot '../../contracts/execution.schema.json'
$fixtures = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'fixtures/execution.json') -Raw | ConvertFrom-Json -AsHashtable

foreach ($group in 'valid', 'invalid') {
    foreach ($fixture in $fixtures['schemaRequests'][$group]) {
        $json = ConvertTo-Json -InputObject $fixture -Depth 8 -Compress
        $valid = Test-Json -Json $json -SchemaFile $schema -ErrorAction SilentlyContinue
        if ($valid -ne ($group -eq 'valid')) {
            throw "Unexpected execution.schema.json result in '$group': $json"
        }
    }
}

'PASS Phase 5 execution schema fixtures.'
