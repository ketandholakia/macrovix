#Requires -Version 7.5

$ErrorActionPreference = 'Stop'
$formSchema = Join-Path $PSScriptRoot '../../contracts/form.schema.json'
$workflowSchema = Join-Path $PSScriptRoot '../../contracts/workflow.schema.json'
$fixtures = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'fixtures/visual.json') -Raw | ConvertFrom-Json -AsHashtable

foreach ($pair in @(
    @{ Name = 'forms'; Schema = $formSchema },
    @{ Name = 'workflows'; Schema = $workflowSchema }
)) {
    foreach ($group in 'valid', 'invalid') {
        foreach ($fixture in $fixtures[$pair.Name][$group]) {
            $json = ConvertTo-Json -InputObject $fixture -Depth 12 -Compress
            $valid = Test-Json -Json $json -SchemaFile $pair.Schema -ErrorAction SilentlyContinue
            if ($valid -ne ($group -eq 'valid')) {
                throw "Unexpected $($pair.Name) schema result in '$group': $json"
            }
        }
    }
}

'PASS Phase 4 form and workflow schema fixtures.'
