param(
    [Parameter(Mandatory = $true)]
    [string]$SourcePath,
    [string]$DestRoot = "D:\FOSSBooks_Custody",
    [string]$Label = "qbw_custody_test",
    [switch]$AllowRecentTlg
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $SourcePath)) {
    throw "Source file not found: $SourcePath"
}

$srcItem = Get-Item $SourcePath
$srcDir = $srcItem.DirectoryName
$baseName = $srcItem.Name

# Safety guard: check companion .TLG modification timestamp unless copying an ADR snapshot or explicitly overridden
$isAdr = $baseName -match '\.adr$'
$tlgCand = @("$SourcePath.TLG", "$SourcePath.tlg") | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $isAdr -and $tlgCand) {
    $tlgItem = Get-Item $tlgCand
    $ageMin = ((Get-Date) - $tlgItem.LastWriteTime).TotalMinutes
    if ($ageMin -lt 10 -and -not $AllowRecentTlg) {
        throw "SAFETY ABORT: Companion TLG '$($tlgItem.Name)' was modified $([math]::Round($ageMin, 1)) minutes ago (likely an active live QuickBooks file). Copy from QuickBooksAutoDataRecovery or an older cold backup instead, or pass -AllowRecentTlg if you verified zero active users."
    }
}

$stamp = (Get-Date).ToString("yyyyMMdd_HHmmss")
$destDir = Join-Path $DestRoot ("{0}_{1}" -f $Label, $stamp)
New-Item -ItemType Directory -Force -Path $destDir | Out-Null

$copied = @()
foreach ($ext in @("", ".ND", ".nd", ".DSN", ".dsn", ".TLG", ".tlg")) {
    $cand = "$SourcePath$ext"
    if (Test-Path $cand) {
        $leaf = Split-Path -Leaf $cand
        $dst = Join-Path $destDir $leaf
        Write-Host "Copying read-only: $cand -> $dst"
        Copy-Item -Path $cand -Destination $dst -Force
        try {
            $item = Get-Item $dst
            $item.Attributes = $item.Attributes -bor [System.IO.FileAttributes]::ReadOnly
        } catch {}
        $hash = (Get-FileHash -Path $dst -Algorithm SHA256).Hash.ToLower()
        $copied += [pscustomobject]@{
            File = $leaf
            Bytes = (Get-Item $dst).Length
            LastWrite = (Get-Item $dst).LastWriteTime.ToString("yyyy-MM-dd HH:mm:ss")
            Sha256 = $hash
        }
    }
}

# Read first 4096 bytes of primary file cleanly to inspect page-0 entropy
$primaryDst = Join-Path $destDir $baseName
$fs = [System.IO.File]::OpenRead($primaryDst)
try {
    $buf = New-Object byte[] 4096
    $read = $fs.Read($buf, 0, 4096)
} finally {
    $fs.Close()
}
$freq = @{}
for ($i = 0; $i -lt $read; $i++) {
    $b = $buf[$i]
    $freq[$b] = ($freq[$b] -as [int]) + 1
}
$entropy = 0.0
foreach ($k in $freq.Keys) {
    $p = $freq[$k] / [double]$read
    $entropy -= $p * [Math]::Log($p, 2)
}

$logPath = Join-Path $destDir "CUSTODY_LOG.md"
$rows = ($copied | ForEach-Object { "| ``$($_.File)`` | $($_.Bytes) | $($_.LastWrite) | ``$($_.Sha256)`` |" }) -join "`r`n"
$log = @"
# Read-Only Company File Custody Record

- Captured At: $((Get-Date).ToString("yyyy-MM-dd HH:mm:ss zzz"))
- Operator: $env:USERDOMAIN\$env:USERNAME on $env:COMPUTERNAME
- Source Path: ``$SourcePath``
- Local Test Folder: ``$destDir``
- Page-0 Probe: $read bytes, Shannon entropy $([math]::Round($entropy, 2)) bits/byte

## Files Captured (ReadOnly attribute set)

| File | Bytes | Source Modified | SHA-256 |
|---|---:|---|---|
$rows

## Handling Rules

1. Original production folder was read-only accessed; zero files were modified on source.
2. Open ``$primaryDst`` locally inside FOSSBooks (`No Company Open -> Open or Restore Company`) to test `.qbw` login, header/sidecar parity, and schema checks without touching production.
"@
Set-Content -Path $logPath -Value $log -Encoding UTF8

Write-Host "=== Custody Copy Complete ==="
Write-Host "Folder:      $destDir"
Write-Host "Custody Log: $logPath"
Write-Host ("Page-0 Ent:  {0:N2} bits/byte" -f $entropy)
