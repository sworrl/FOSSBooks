param(
    [string]$Version = "27.001.011",
    [string]$Channel = "stable",
    [string]$FeedDir = "",
    [string]$Thumbprint = "1DD591FE302792619448B852E6D30BB4CAB30833",
    [switch]$GitHub
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

if ([string]::IsNullOrWhiteSpace($FeedDir)) {
    $FeedDir = Join-Path $Root "dist\update-feed"
}

Write-Host "=== Maintainer Release Driver: FOSSBooks v$Version ($Channel) ==="
& "$PSScriptRoot\package-windows.ps1" -Thumbprint $Thumbprint -Version $Version -Channel $Channel
if ($LASTEXITCODE -ne 0) { throw "package-windows.ps1 failed" }

New-Item -ItemType Directory -Force -Path $FeedDir | Out-Null
$distDir = Join-Path $Root "dist"
$files = @(
    "FOSSBooks-Setup-$Version-x64.exe",
    "fossbooks.exe",
    "fossbooks-db.exe",
    "fossbooks-launcher.exe",
    "fossbooks-brand-studio.exe",
    "SHA256SUMS.txt",
    "releases.json"
)
foreach ($f in $files) {
    $src = Join-Path $distDir $f
    if (Test-Path $src) {
        Copy-Item $src (Join-Path $FeedDir $f) -Force
    }
}

Write-Host "Published signed update feed to: $FeedDir"
Write-Host "Clients / FOSSBooks Launcher can consume: $FeedDir\releases.json"

if ($GitHub) {
    $tag = "v$Version"
    $uploadArgs = $files | ForEach-Object { Join-Path $FeedDir $_ }
    $notesFile = Join-Path $FeedDir "RELEASE_NOTES.md"
    $notesMd = @"
# FOSSBooks $Version ($Channel)

64-bit Rust accounting, wholesale, and manufacturing suite signed by Falcon Technix (`1DD591FE302792619448B852E6D30BB4CAB30833`).

## Components
- **FOSSBooks Desktop (`fossbooks.exe`)**: Vogur double-entry ledger, Ristill PDF/GDI print engine, and Urðarbrunnr v2 client.
- **Urðarbrunnr Server (`fossbooks-db.exe`)**: XChaCha20-Poly1305 encrypted `redb` vault with SHA-512 audit chain and Fjölsviðr RPC over Named Pipe / TCP / HTTP.
- **Gantry Launcher (`fossbooks-launcher.exe`)**: Signed system tray suite launcher and GitHub Releases SHA-256 + Authenticode updater.
- **Merkir Brand Studio (`fossbooks-brand-studio.exe`)**: White-label branding SDK, palette sampler, and distribution packager.
- **FOSSBooks Setup (`FOSSBooks-Setup-$Version-x64.exe`)**: Self-contained 64-bit Windows installer.
"@
    [System.IO.File]::WriteAllText($notesFile, $notesMd, (New-Object System.Text.UTF8Encoding($false)))
    Write-Host "Creating GitHub Release $tag via gh..."
    gh release create $tag @uploadArgs --title "FOSSBooks $Version" --notes-file $notesFile
    if ($LASTEXITCODE -ne 0) { throw "gh release create failed" }
}
