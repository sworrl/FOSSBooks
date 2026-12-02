# FOSSBooks 27 White-Label Branding SDK & Customer Letterhead Guide

![FOSSBooks Brand Studio SDK](screenshots/brand-studio-dark.png)

FOSSBooks includes both built-in customer branding inside the standard app and a dedicated white-label distribution builder (`fossbooks-brand-studio.exe`) so partners, MSPs, and internal IT teams can package rebranded installs without maintaining a custom fork.

## Two Ways to Brand FOSSBooks

### 1. Standard Non-Branded App (`Forms & Letterhead` Tab)

Every copy of `fossbooks.exe` includes `Forms & Letterhead` (`File -> Form Templates & Letterhead...`, `Lists -> Form Templates & Letterhead...`, or the left sidebar):

- Load any PNG or JPEG company logo and click `Sample Colors` to extract a coordinated primary, accent, table band, border, and sidebar palette from the logo pixels.
- Pick one of four vector form layouts (`Classic Left Logo`, `Modern Banner Header`, `Centered Formal Letterhead`, `Compact Wholesale Header`), set company address/contact fields, toggle `Ship-To`, `Lot`, `U/M`, `Signature Line`, and `Remit Payment Stub`, and customize form titles/watermarks.
- Optionally check `Apply Brand Colors & Display Name to App UI` to tint the title bar, sidebar, highlights, and action buttons inside the standard app and save directly to `%LOCALAPPDATA%\FOSSBooks\branding\`.

### 2. White-Label Distribution SDK (`fossbooks-brand-studio.exe`)

Launch `fossbooks-brand-studio.exe` directly or click `BRAND STUDIO SDK` in `FOSSBooks Launcher`:

1. Set **App Display Name** (e.g. `AcmeBooks 27`), optional header subtitle, and **Brand Slug** (`acmebooks`).
2. Load logo artwork and click `Sample Colors` (or pick presets / custom RGB colors) while previewing live in `App UI (Dark)`, `App UI (Light)`, and `Invoice Letterhead`.
3. Configure letterhead/form toggles, **Source EXEs Dir**, **Output Dir**, and **Upstream Feed** (`https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json` by default).
4. Click `Build Branded Package`. Brand Studio writes `<out_dir>\<slug>-branded\`:
   - Copies of signed `fossbooks.exe`, `fossbooks-db.exe`, `fossbooks-launcher.exe`, and `fossbooks-brand-studio.exe`
   - `branding/branding.json` + portable `branding/logo.png`
   - Multi-resolution Windows icon `icons/brand.ico` (`16`, `32`, `48`, `64`, `128`, `256` px PNG-in-ICO)
   - `Install-<slug>.ps1` installing into `%LOCALAPPDATA%\Programs\<AppName>`, creating Desktop/Start Menu shortcuts with `brand.ico`, and registering the rebranded folder with `fossbooks-launcher.exe`
   - Distributable archive `<slug>-<version>-Branded.zip`

Headless CLI mode for scripted builds:

```powershell
fossbooks-brand-studio.exe --build --brand-dir .\my-branding --source-dir .\dist --out-dir .\out
```

## Non-Destructive Upstream Updates for Rebranded Packages

When `Install-<slug>.ps1` registers the install directory in `%LOCALAPPDATA%\FOSSBooks\Launcher\installed.json` (or when `fossbooks-launcher.exe` runs directly out of the rebranded folder containing `branding\branding.json`):

1. `fossbooks-launcher.exe` checks `upstream_feed_url` from `branding.json` (defaulting to official GitHub Releases).
2. SHA-256 checksums and Authenticode signatures are verified against the pinned release certificate before applying any update.
3. Updates replace only signed `.exe` binaries (`fossbooks.exe`, `fossbooks-db.exe`, `fossbooks-launcher.exe`, `fossbooks-brand-studio.exe`). `branding\*` and `icons\*` are never overwritten or deleted, so upstream bug fixes and accounting features land directly inside the rebranded distribution.

## Branding Discovery Order

At startup, `fossbooks.exe` resolves `FormBranding` in this order (`crates/fossbooks-print/src/branding.rs`):

1. `--branding-dir <path>` CLI argument
2. `FOSSBOOKS_BRANDING_DIR` environment variable
3. `%LOCALAPPDATA%\FOSSBooks\branding\` (standard app per-user customization)
4. `<exe_dir>\branding\` (shipped inside rebranded / setup-deployed packages)
5. Generic zero-PII defaults using the loaded company file name
