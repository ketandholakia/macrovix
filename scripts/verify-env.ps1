Set-StrictMode -Version Latest

function Resolve-ToolDirectory {
    param(
        [Parameter(Mandatory = $true)][string] $Name,
        [string[]] $PreferredPaths = @(),
        [string] $SearchPath = $env:PATH
    )
    foreach ($candidate in $PreferredPaths) {
        if ($candidate -and (Test-Path -LiteralPath $candidate -PathType Leaf)) {
            return (Split-Path -Parent $candidate)
        }
    }
    if ($SearchPath) {
        foreach ($dir in ($SearchPath -split ';')) {
            $trimmed = $dir.Trim().Trim('"')
            if (-not $trimmed) { continue }
            $full = Join-Path $trimmed $Name
            if (Test-Path -LiteralPath $full -PathType Leaf) {
                return $trimmed
            }
        }
    }
    throw "Required tool '$Name' could not be resolved from pinned locations or PATH. Install or repair the toolchain and retry."
}

function New-DeterministicVerificationPath {
    param(
        [string] $OriginalPath = $env:PATH,
        [string] $CargoBin = (Join-Path $HOME '.cargo\bin'),
        [string] $DotnetDir = (Join-Path $env:ProgramFiles 'dotnet'),
        [string] $PowerShellExe = (Get-Process -Id $PID).Path,
        [string[]] $ExtraToolDirs = @()
    )
    $resolvedCargo = Resolve-ToolDirectory -Name 'cargo.exe' -PreferredPaths @((Join-Path $CargoBin 'cargo.exe')) -SearchPath $OriginalPath
    $null = Resolve-ToolDirectory -Name 'rustc.exe' -PreferredPaths @((Join-Path $resolvedCargo 'rustc.exe')) -SearchPath $OriginalPath
    $resolvedDotnet = Resolve-ToolDirectory -Name 'dotnet.exe' -PreferredPaths @((Join-Path $DotnetDir 'dotnet.exe')) -SearchPath $OriginalPath
    $resolvedNode = Resolve-ToolDirectory -Name 'node.exe' -PreferredPaths @(
        (Join-Path $env:ProgramFiles 'nodejs\node.exe')
    ) -SearchPath $OriginalPath
    $resolvedGit = Resolve-ToolDirectory -Name 'git.exe' -PreferredPaths @(
        (Join-Path $env:ProgramFiles 'Git\cmd\git.exe'),
        (Join-Path $env:ProgramFiles 'Git\bin\git.exe')
    ) -SearchPath $OriginalPath
    $resolvedPs = if ($PowerShellExe -and (Test-Path -LiteralPath $PowerShellExe -PathType Leaf)) {
        Split-Path -Parent $PowerShellExe
    } else {
        Resolve-ToolDirectory -Name 'pwsh.exe' -SearchPath $OriginalPath
    }

    $candidates = @(
        $resolvedCargo,
        $resolvedDotnet,
        $resolvedNode,
        $resolvedGit,
        $resolvedPs
    ) + $ExtraToolDirs + @(
        (Join-Path $env:SystemRoot 'System32'),
        $env:SystemRoot,
        (Join-Path $env:SystemRoot 'System32\Wbem'),
        (Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0')
    )

    $seen = [System.Collections.Generic.HashSet[string]]::new([System.StringComparer]::OrdinalIgnoreCase)
    $deduped = [System.Collections.Generic.List[string]]::new()
    foreach ($raw in $candidates) {
        if (-not $raw) { continue }
        $norm = $raw.Trim().Trim('"').TrimEnd('\', '/')
        if (-not $norm) { continue }
        if ($norm.Length -eq 2 -and $norm[1] -eq ':') { $norm = "$norm\" }
        if ($seen.Add($norm)) {
            $deduped.Add($norm)
        }
    }

    $constructed = ($deduped -join ';')
    [PSCustomObject]@{
        OriginalLength    = if ($OriginalPath) { $OriginalPath.Length } else { 0 }
        ConstructedLength = $constructed.Length
        EntryCount        = $deduped.Count
        Path              = $constructed
    }
}
