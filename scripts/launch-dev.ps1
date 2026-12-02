$ErrorActionPreference = 'Stop'

$repoRoot = Split-Path -Parent $PSScriptRoot
$dataDir = Join-Path $env:LOCALAPPDATA 'FOSSBooks\data'

function Resolve-LatestBinary {
    param([Parameter(Mandatory = $true)][string]$Name)

    $candidates = @(
        (Join-Path $repoRoot "target\debug\$Name"),
        (Join-Path $repoRoot "target\release\$Name"),
        (Join-Path $repoRoot "dist\$Name")
    ) | Where-Object { Test-Path $_ }

    if (-not $candidates) {
        throw "No built binary found for $Name under target\debug, target\release, or dist."
    }

    return ($candidates | ForEach-Object { Get-Item $_ } | Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 1).FullName
}

$dbExe = Resolve-LatestBinary 'fossbooks-db.exe'
$appExe = Resolve-LatestBinary 'fossbooks.exe'
$dbBuiltUtc = (Get-Item $dbExe).LastWriteTimeUtc

$existingDb = Get-Process fossbooks-db -ErrorAction SilentlyContinue | Select-Object -First 1
$needStartDb = $true
if ($existingDb) {
    $runningExe = $null
    try { $runningExe = $existingDb.Path } catch {}
    $startedUtc = $existingDb.StartTime.ToUniversalTime()
    if ($runningExe -eq $dbExe -and $startedUtc -ge $dbBuiltUtc) {
        $needStartDb = $false
    } else {
        Get-Process fossbooks-db -ErrorAction SilentlyContinue | Stop-Process -Force
        Start-Sleep -Milliseconds 300
    }
}

if ($needStartDb) {
    Start-Process -FilePath $dbExe `
        -ArgumentList @('--data-dir', $dataDir, '--seed-demo') `
        -WorkingDirectory $repoRoot `
        -WindowStyle Minimized

    for ($i = 0; $i -lt 15; $i++) {
        if (Get-ChildItem '\\.\pipe\' -Filter 'fossbooks-db' -ErrorAction SilentlyContinue) {
            break
        }
        Start-Sleep -Milliseconds 200
    }
}

Start-Process -FilePath $appExe -WorkingDirectory $repoRoot
