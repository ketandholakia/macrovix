#Requires -Version 7.5

$ErrorActionPreference = 'Stop'
$contracts = Join-Path $PSScriptRoot '../../contracts'
$passCount = 0

function Assert-Fixture {
    param(
        [string] $Name,
        [string] $Schema,
        [System.Collections.IDictionary] $Fixture,
        [switch] $Invalid
    )

    $json = ConvertTo-Json -InputObject $Fixture -Depth 16 -Compress
    $schemaFile = Join-Path $contracts "$Schema.schema.json"
    try {
        $valid = Test-Json -Json $json -SchemaFile $schemaFile -FetchExternalReference
    }
    catch {
        if (-not $Invalid -or $_.FullyQualifiedErrorId -notlike 'InvalidJsonAgainstSchemaDetailed,*') {
            throw
        }
        $valid = $false
    }
    if ($valid -eq $Invalid.IsPresent) {
        throw "Unexpected verdict for '$Name' against $Schema."
    }
    Write-Output "PASS $Name"
    $script:passCount++
}

function New-Target {
    @{
        session = @{ id = 'session-a'; generation = 3 }
        document = @{ id = 'doc-a'; type = 'document'; session = @{ id = 'session-a'; generation = 3 } }
        page = @{ id = 'page-a'; type = 'page'; session = @{ id = 'session-a'; generation = 3 } }
        layer = @{ id = 'layer-a'; type = 'layer'; session = @{ id = 'session-a'; generation = 3 } }
    }
}

function New-Rectangle {
    @{
        target = New-Target
        geometry = @{ x = -1.5; y = 2; width = 10; height = 20; unit = 'mm' }
    }
}

function New-RpcError {
    param([string] $Outcome, [bool] $Retryable = $false)
    @{
        jsonrpc = '2.0'
        id = 'request-a'
        error = @{
            code = -32001
            message = 'Fixture error'
            data = @{ correlationId = 'correlation-a'; outcome = $Outcome; retryable = $Retryable }
        }
    }
}

foreach ($unit in 'mm', 'in', 'pt') {
    $rectangle = New-Rectangle
    $rectangle.geometry.unit = $unit
    Assert-Fixture "rectangle in $unit" shape-create-rectangle $rectangle
}
foreach ($field in 'session', 'document', 'page', 'layer') {
    $rectangle = New-Rectangle
    $rectangle.target.Remove($field)
    Assert-Fixture "missing $field target" shape-create-rectangle $rectangle -Invalid
}
$rectangle = New-Rectangle
$rectangle.target.page.type = 'layer'
Assert-Fixture 'wrong handle type' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.target.layer.session.Remove('generation')
Assert-Fixture 'unscoped object handle' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.target.session.generation = -1
Assert-Fixture 'negative generation' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.target.session.generation = 9007199254740992
Assert-Fixture 'generation not safe across bindings' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.geometry.width = 0
Assert-Fixture 'zero width' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.geometry.height = -1
Assert-Fixture 'negative height' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.geometry.unit = 'px'
Assert-Fixture 'unsupported measurement unit' shape-create-rectangle $rectangle -Invalid
$rectangle = New-Rectangle
$rectangle.geometry.x = [double]::PositiveInfinity
Assert-Fixture 'non-finite coordinate' shape-create-rectangle $rectangle -Invalid

$execution = @{
    projectId = 'project-a'
    runtime = 'vba'
    entryPoint = 'Fixture'
    arguments = @{}
    timeoutMs = 1000
    permissionProfileId = 'permission-a'
    target = New-Target
}
Assert-Fixture 'targeted VBA execution' execution $execution
$execution.Remove('target')
Assert-Fixture 'VBA execution without target' execution $execution -Invalid
$execution.runtime = 'dotnet'
Assert-Fixture 'host-neutral execution request' execution $execution

$event = @{ session = @{ id = 'session-a'; generation = 3 }; sequence = 0; type = 'fixture'; payload = @{} }
Assert-Fixture 'generation-scoped event' event $event
$event.session = 'session-a'
Assert-Fixture 'event using a bare session ID' event $event -Invalid

Assert-Fixture 'rectangle RPC request' rpc @{
    jsonrpc = '2.0'; id = 'request-a'; method = 'shape.createRectangle'; params = New-Rectangle
}
Assert-Fixture 'rectangle RPC request without params' rpc @{
    jsonrpc = '2.0'; id = 'request-a'; method = 'shape.createRectangle'
} -Invalid
Assert-Fixture 'rectangle RPC notification' rpc @{
    jsonrpc = '2.0'; method = 'shape.createRectangle'; params = New-Rectangle
} -Invalid
Assert-Fixture 'rectangle RPC request without explicit target' rpc @{
    jsonrpc = '2.0'; id = 'request-a'; method = 'shape.createRectangle'; params = @{ geometry = (New-Rectangle).geometry }
} -Invalid
Assert-Fixture 'RPC success' rpc @{
    jsonrpc = '2.0'; id = 'request-a'; result = @{ outcome = 'SUCCEEDED'; value = $null }
}
foreach ($outcome in 'NOT_DISPATCHED', 'FAILED', 'UNKNOWN') {
    Assert-Fixture "RPC $outcome" rpc (New-RpcError $outcome)
}
Assert-Fixture 'explicitly retryable pre-dispatch error' rpc (New-RpcError NOT_DISPATCHED $true)
foreach ($outcome in 'UNKNOWN', 'FAILED') {
    Assert-Fixture "retryable $outcome" rpc (New-RpcError $outcome $true) -Invalid
}
$reply = New-RpcError NOT_DISPATCHED
$reply.id = $null
Assert-Fixture 'error before request ID is known' rpc $reply
$reply.error.data.outcome = 'UNKNOWN'
Assert-Fixture 'unknown outcome without request ID' rpc $reply -Invalid
$reply = New-RpcError FAILED
$reply.error.Remove('data')
Assert-Fixture 'unstructured RPC error' rpc $reply -Invalid
$reply = New-RpcError FAILED
$reply.error.data.Remove('correlationId')
Assert-Fixture 'uncorrelated RPC error' rpc $reply -Invalid
Assert-Fixture 'RPC success without outcome' rpc @{
    jsonrpc = '2.0'; id = 'request-a'; result = @{ value = 1 }
} -Invalid
Assert-Fixture 'RPC success with an unknown outcome' rpc @{
    jsonrpc = '2.0'; id = 'request-a'; result = @{ outcome = 'UNKNOWN'; value = 1 }
} -Invalid

Write-Output "$passCount contract fixtures passed."
