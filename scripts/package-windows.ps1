param(
    [string]$Thumbprint = "1DD591FE302792619448B852E6D30BB4CAB30833",
    [string]$Version = "27.001.008",
    [string]$Channel = "stable",
    [string]$BrandingDir = "",
    [string]$ClientTag = ""
)

$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Set-Location $Root

function Sign-Binary([string]$Path, $Cert) {
    if (-not (Test-Path $Path)) { throw "Missing binary to sign: $Path" }
    $sig = $null
    try {
        $sig = Set-AuthenticodeSignature -FilePath $Path -Certificate $Cert -HashAlgorithm SHA256 -TimestampServer "http://timestamp.digicert.com" -ErrorAction Stop
    } catch {
        Write-Host "  Timestamp server unavailable; signing without timestamp..."
        $sig = Set-AuthenticodeSignature -FilePath $Path -Certificate $Cert -HashAlgorithm SHA256 -ErrorAction Stop
    }
    if ($sig.Status -ne "Valid") {
        $sig = Set-AuthenticodeSignature -FilePath $Path -Certificate $Cert -HashAlgorithm SHA256 -ErrorAction Stop
    }
    if ($sig.Status -ne "Valid") {
        throw "Authenticode signature failed for $Path : $($sig.Status) ($($sig.StatusMessage))"
    }
    Write-Host "  Signed OK: $Path ($($sig.SignerCertificate.Thumbprint))"
}

Write-Host "=== 1. Locate Falcon Technix code-signing certificate ==="
$cert = Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert | Where-Object { $_.Thumbprint -eq $Thumbprint } | Select-Object -First 1
if (-not $cert) {
    throw "Code signing certificate $Thumbprint not found in Cert:\CurrentUser\My"
}
Write-Host "Using Cert: $($cert.Subject) [$($cert.Thumbprint)]"

Write-Host "=== 2. Build branding ICO/PNG assets ==="
python "$Root\scripts\build_assets.py"
if ($LASTEXITCODE -ne 0) { throw "build_assets.py failed" }
python "$Root\scripts\build_icons.py"
if ($LASTEXITCODE -ne 0) { throw "build_icons.py failed" }

Write-Host "=== 3. Build 64-bit release binaries (fossbooks-db, fossbooks-desktop, fossbooks-launcher, fossbooks-brand-studio) ==="
Get-Process fossbooks-db,fossbooks-launcher,fossbooks-brand-studio -ErrorAction SilentlyContinue | Stop-Process -Force
cargo build --release -p fossbooks-db -p fossbooks-desktop -p fossbooks-launcher -p fossbooks-brand-studio
if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }

$appExe      = "$Root\target\release\fossbooks.exe"
$dbExe       = "$Root\target\release\fossbooks-db.exe"
$launcherExe = "$Root\target\release\fossbooks-launcher.exe"
$studioExe   = "$Root\target\release\fossbooks-brand-studio.exe"

Write-Host "=== 4. Sign release EXEs ==="
Sign-Binary $appExe $cert
Sign-Binary $dbExe $cert
Sign-Binary $launcherExe $cert
Sign-Binary $studioExe $cert

Write-Host "=== 5. Pack signed payload.fbpkg ==="
$payloadPath = "$Root\target\release\payload.fbpkg"
$packArgs = @(
    "$Root\scripts\pack_payload.py",
    $payloadPath,
    "fossbooks.exe=$appExe",
    "fossbooks-db.exe=$dbExe",
    "fossbooks-launcher.exe=$launcherExe",
    "fossbooks-brand-studio.exe=$studioExe",
    "icons/fossbooks.ico=$Root\assets\branding\fossbooks.ico",
    "icons/fossbooks-db.ico=$Root\assets\branding\fossbooks-db.ico",
    "icons/fossbooks-file.ico=$Root\assets\branding\fossbooks-file.ico"
)

$hasClientBranding = -not [string]::IsNullOrWhiteSpace($BrandingDir)
$resolvedBranding = $null
if ($hasClientBranding) {
    $resolvedBranding = (Resolve-Path $BrandingDir).Path
    $bJson = Join-Path $resolvedBranding "branding.json"
    if (-not (Test-Path $bJson)) { throw "Missing branding.json in $resolvedBranding" }
    Write-Host "  Bundling client branding overlay from: $resolvedBranding"
    $packArgs += "branding/branding.json=$bJson"
    foreach ($logoExt in @("png", "jpg", "jpeg")) {
        $logoFile = Join-Path $resolvedBranding "logo.$logoExt"
        if (Test-Path $logoFile) {
            $packArgs += "branding/logo.$logoExt=$logoFile"
        }
    }
}

python @packArgs
if ($LASTEXITCODE -ne 0) { throw "pack_payload.py failed" }

Write-Host "=== 6. Build self-contained 64-bit setup installer ==="
$env:FOSSBOOKS_PAYLOAD_PATH = $payloadPath
cargo build --release -p fossbooks-setup
if ($LASTEXITCODE -ne 0) { throw "cargo build --release -p fossbooks-setup failed" }
Remove-Item Env:\FOSSBOOKS_PAYLOAD_PATH -ErrorAction SilentlyContinue

if ($hasClientBranding) {
    $tag = if ([string]::IsNullOrWhiteSpace($ClientTag)) { "custom" } else { $ClientTag.Trim() }
    $clientRoot = "$Root\dist\client-builds"
    $clientAppDir = "$clientRoot\$tag"
    $clientBrandDest = "$clientAppDir\branding"
    New-Item -ItemType Directory -Force -Path $clientRoot,$clientAppDir,$clientBrandDest | Out-Null

    $cSetup = "$clientRoot\FOSSBooks-Setup-$tag-$Version-x64.exe"
    Copy-Item "$Root\target\release\fossbooks-setup.exe" $cSetup -Force
    Copy-Item $appExe "$clientAppDir\fossbooks.exe" -Force
    Copy-Item $dbExe "$clientAppDir\fossbooks-db.exe" -Force
    Copy-Item $launcherExe "$clientAppDir\fossbooks-launcher.exe" -Force
    Copy-Item $studioExe "$clientAppDir\fossbooks-brand-studio.exe" -Force
    Copy-Item (Join-Path $resolvedBranding "*") $clientBrandDest -Force

    Write-Host "=== 7. Sign client-branded installer & verify ==="
    Sign-Binary $cSetup $cert
    $v = Get-AuthenticodeSignature $cSetup
    if ($v.Status -ne "Valid") { throw "Verification failed for $cSetup : $($v.Status)" }
    $sz = (Get-Item $cSetup).Length
    Write-Host ("VERIFIED CLIENT BUILD | {0} | {1} bytes | Status={2} | Thumbprint={3}" -f (Split-Path -Leaf $cSetup), $sz, $v.Status, $v.SignerCertificate.Thumbprint)
    Write-Host "Client portable folder ready: $clientAppDir"
    return
}

$distDir = "$Root\dist"
New-Item -ItemType Directory -Force -Path $distDir | Out-Null
$distApp      = "$distDir\fossbooks.exe"
$distDb       = "$distDir\fossbooks-db.exe"
$distLauncher = "$distDir\fossbooks-launcher.exe"
$distStudio   = "$distDir\fossbooks-brand-studio.exe"
$distSetup    = "$distDir\FOSSBooks-Setup-$Version-x64.exe"

Copy-Item $appExe $distApp -Force
Copy-Item $dbExe $distDb -Force
Copy-Item $launcherExe $distLauncher -Force
Copy-Item $studioExe $distStudio -Force
Copy-Item "$Root\target\release\fossbooks-setup.exe" $distSetup -Force

Write-Host "=== 7. Sign installer & verify all artifacts in dist/ ==="
Sign-Binary $distSetup $cert

$assetsMeta = @()
$componentsMeta = @()
$shaLines = @()

$setupLeaf = "FOSSBooks-Setup-$Version-x64.exe"
$compInfo = @{
    "fossbooks.exe" = @{ id = "fossbooks-desktop"; display = "FOSSBooks"; notes = "64-bit desktop accounting & wholesale ERP" }
    "fossbooks-db.exe" = @{ id = "fossbooks-db"; display = "Urðarbrunnr DB"; notes = "Encrypted multi-user database server" }
    "fossbooks-launcher.exe" = @{ id = "fossbooks-launcher"; display = "FOSSLauncher"; notes = "System tray suite updater & launcher" }
    "fossbooks-brand-studio.exe" = @{ id = "fossbooks-brand-studio"; display = "Brand Studio"; notes = "White-label branding SDK, palette sampler & package builder" }
    $setupLeaf = @{ id = "fossbooks-setup"; display = "FOSSSetup"; notes = "Signed 64-bit Windows installer" }
}

foreach ($f in @($distSetup, $distApp, $distDb, $distLauncher, $distStudio)) {
    $v = Get-AuthenticodeSignature $f
    if ($v.Status -ne "Valid") {
        throw "Verification failed for $f : $($v.Status)"
    }
    $sz = (Get-Item $f).Length
    $hash = (Get-FileHash -Path $f -Algorithm SHA256).Hash.ToLower()
    $leaf = Split-Path -Leaf $f
    $shaLines += "$hash  $leaf"
    $assetsMeta += [ordered]@{
        name = $leaf
        size = $sz
        url = $leaf
        sha256 = $hash
        thumbprint = $v.SignerCertificate.Thumbprint
    }
    if ($compInfo.ContainsKey($leaf)) {
        $ci = $compInfo[$leaf]
        $componentsMeta += [ordered]@{
            id = $ci.id
            display_name = $ci.display
            exe_name = $leaf
            version = $Version
            tag = "v$Version"
            url = $leaf
            sha256 = $hash
            thumbprint = $v.SignerCertificate.Thumbprint
            size = $sz
            notes = $ci.notes
            platform = "windows"
        }
    }
    Write-Host ("VERIFIED | {0,-34} | {1,10} bytes | Status={2} | Thumbprint={3}" -f $leaf, $sz, $v.Status, $v.SignerCertificate.Thumbprint)
}

$shaLines | Set-Content -Path "$distDir\SHA256SUMS.txt" -Encoding ASCII
$manifest = [ordered]@{
    version = $Version
    tag = "v$Version"
    channel = $Channel
    published_at = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    notes = "FOSSBooks ${Version}: URD-first writes + QB outbox, frameless themed top bar, Vector PDF & Win32 GDI print engine, standalone QB onboarding, per-user OAuth PKCE, tray FOSSBooks Launcher."
    assets = $assetsMeta
    components = $componentsMeta
}
[System.IO.File]::WriteAllText("$distDir\releases.json", ($manifest | ConvertTo-Json -Depth 6), (New-Object System.Text.UTF8Encoding($false)))
Write-Host "Generated $distDir\SHA256SUMS.txt and multi-component $distDir\releases.json"
