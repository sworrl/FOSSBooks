param(
    [switch]$WithServer,
    [switch]$DebugBuild
)

$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$dataDir = Join-Path $env:LOCALAPPDATA 'FOSSBooks\data'

function Resolve-LatestBinary {
    param([Parameter(Mandatory = $true)][string]$Name)

    $candidates = if ($DebugBuild) {
        @(
            (Join-Path $repoRoot "target\debug\$Name"),
            (Join-Path $repoRoot "target\release\$Name"),
            (Join-Path $repoRoot "dist\$Name")
        ) | Where-Object { Test-Path $_ }
    } else {
        $rel = @(
            (Join-Path $repoRoot "target\release\$Name"),
            (Join-Path $repoRoot "dist\$Name")
        ) | Where-Object { Test-Path $_ }
        if ($rel) {
            $rel
        } else {
            @(
                (Join-Path $repoRoot "target\debug\$Name")
            ) | Where-Object { Test-Path $_ }
        }
    }

    if (-not $candidates) {
        throw "No built binary found for $Name under target\debug, target\release, or dist."
    }

    return ($candidates | ForEach-Object { Get-Item $_ } | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1).FullName
}

$appExe = Resolve-LatestBinary 'fossbooks.exe'

if ($WithServer) {
    $dbExe = Resolve-LatestBinary 'fossbooks-db.exe'
    Start-Process -FilePath $dbExe `
        -ArgumentList @('--data-dir', $dataDir, '--auto-start') `
        -WorkingDirectory $repoRoot
}

Start-Process -FilePath $appExe -WorkingDirectory $repoRoot
