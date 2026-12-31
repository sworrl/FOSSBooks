# FOSSBooks 27

![FOSSBooks 27 Hero Banner](docs/images/hero-banner.png)

FOSSBooks (`27.001.008`) is a 64-bit pure-Rust double-entry accounting, multi-site inventory, and multi-user ERP suite designed as an on-premise replacement for legacy 32-bit QuickBooks Enterprise Desktop installations.

New downloads work standalone out of the box with zero external database dependencies, supporting seven QuickBooks-style industry editions alongside `.IIF` and `QBXML` import, deterministic PDF 1.4 / Win32 GDI printing, team chat record handoffs, and a GitHub-backed Windows tray updater.

> Full onboarding walkthrough: [docs/ONBOARDING.md](docs/ONBOARDING.md) | White-label SDK & customer branding: [docs/BRANDING_SDK.md](docs/BRANDING_SDK.md) | Latest installer & binaries: [Releases (`v27.001.008`)](https://github.com/sworrl/FOSSBooks/releases/latest)

## Supported Industry Editions

Every fresh database initializes `$0.00` GAAP accounts, default terms (`C.O.D.`, `Net 7`, `Net 14`, `Net 30`), tax codes (`Non` and editable `Tax`), reporting classes, inventory/work sites, and starter catalog items for the chosen industry:

| Edition | GL Accounts | Classes | Sites | Starter Items | Focus |
|---|---:|---:|---:|---:|---|
| **Manufacturing & Wholesale** | 23 | 2 | 2 | 3 | Multi-site inventory, BOM assemblies, wholesale lots, freight, sales reps |
| **Contractor / Construction** | 19 | 3 | 2 | 3 | Retainage AR/AP, subcontractor tracking, progress billing, change orders |
| **Retail / Point of Sale** | 18 | 2 | 2 | 3 | Register cash drawer, POS clearing, gift cards, taxable storefront SKUs |
| **Nonprofit (501(c)(3))** | 18 | 3 | 1 | 3 | Restricted vs. unrestricted net assets, grants, pledges, Form 990 classes |
| **General Business** | 17 | 2 | 1 | 3 | Product and service SMB general ledger with standard sales tax |
| **Professional Services** | 16 | 2 | 1 | 3 | Unbilled time/expense WIP, client retainers, subconsultants, pass-through costs |
| **Accountant / Bookkeeping** | 16 | 3 | 1 | 3 | CAS write-ups, tax prep, WIP, client tax escrow, firm divisions |

![7 Industry Editions & Signed Binary Footprint](docs/images/rds-footprint-chart.png)

## System Architecture

![FOSSBooks 27 System Architecture](docs/images/architecture-overview.png)

```mermaid
flowchart TD
    subgraph Clients["Client & Tray Layer"]
        D["fossbooks.exe (Win32 + egui + GDI Print)"]
        W["fossbooks-web (WASM Browser UI)"]
        L["fossbooks-launcher.exe (Windows Tray Updater)"]
    end

    subgraph Shared["Shared Domain, Print & Wire Protocol"]
        C["fossbooks-core (Money i64 Ledger + 7 Editions)"]
        P["fossbooks-print (PDF 1.4 + Win32 winspool)"]
        R["fossbooks-proto (Fjolsvior HMAC-SHA512 RPC)"]
    end

    subgraph Storage["Urðarbrunnr Storage & Optional Bridge"]
        S["fossbooks-db.exe (Named Pipe / TCP :24840 / HTTP-WS :24841)"]
        U["fossbooks-urd (redb + DPAPI + XChaCha20-Poly1305 + SHA-512 Chain)"]
        G["Optional QB Outbox Bridge (Default OFF via --piparr-url)"]
    end

    D --> C
    D --> P
    D -->|"Named Pipe or Signed TCP"| S
    W -->|"HTTP/JSON-RPC + WebSocket"| S
    L -->|"HTTPS GitHub releases.json + SHA-256 + Authenticode"| D
    S --> C
    S --> R
    S --> U
    S -.->|"Opt-in Parallel Migration Only"| G
```

## Screenshots

### Per-User Company Startup & Safe `.qbw` Probe
![FOSSBooks Company Startup & RDS Login](docs/screenshots/company-startup-dark.png)

### Multi-Edition Onboarding (Fresh Urðarbrunnr or QuickBooks Import)
![FOSSBooks Onboarding & Editions](docs/screenshots/onboarding-dark.png)

### Home Workflow (Dark & Light Themes)
![FOSSBooks Home Dark](docs/screenshots/home-dark.png)
![FOSSBooks Home Light](docs/screenshots/home-light.png)

### Invoices, Forms & Letterhead Designer, Print Preview & Reports
![FOSSBooks Create Invoice](docs/screenshots/invoice-dark.png)
![FOSSBooks Forms & Letterhead Designer](docs/screenshots/form-designer-dark.png)
![FOSSBooks Print Preview](docs/screenshots/print-preview-dark.png)
![FOSSBooks Report Center](docs/screenshots/reports-dark.png)

### FOSSBooks Launcher & Brand Studio SDK
![FOSSBooks Launcher](docs/screenshots/launcher.png)
![FOSSBooks Brand Studio SDK](docs/screenshots/brand-studio-dark.png)

## Workspace Crates

- `crates/fossbooks-core`: Fixed-point `Money(i64)` cents, double-entry ledger posting (`post_invoice`, `post_receive_payment`, `save_sales_order`, `save_purchase_order`, `post_bill`, `pay_bills`, `post_check`, `post_deposit`, `adjust_inventory`, `build_assembly`, `post_journal_entry`), UOM conversions, BOM assemblies, all 7 QuickBooks-style editions, and 15 financial/inventory reports.
- `crates/fossbooks-urd`: Urðarbrunnr v2 encrypted storage backed by `redb`, Windows DPAPI machine-scope master key (`D:P(A;;FA;;;SY)(A;;FA;;;BA)`), HKDF-SHA512 subkeys, XChaCha20-Poly1305 AEAD records, SHA-512 hash-chained audit ledger, decrypt-verified backups, `.IIF` / `QBXML` importer, and fresh company seeding.
- `crates/fossbooks-proto`: Shared RPC protocol, length-prefixed framing, and Fjölsviðr HMAC-SHA512 request signing with replay protection.
- `crates/fossbooks-db`: Multi-user database daemon (`fossbooks-db.exe`) serving Windows RDS sessions over Named Pipe (`\\.\pipe\fossbooks-db`), LAN clients over signed TCP (`127.0.0.1:24840`), and browser clients over HTTP/JSON-RPC + WebSocket (`127.0.0.1:24841`).
- `crates/fossbooks-print`: Deterministic 72pt PDF 1.4 layout engine and direct Windows GDI printing (`winspool.drv`) for invoices, sales orders, purchase orders, checks, pick lists, customer statements, and multi-page financial reports.
- `crates/fossbooks-ui`: Shared `egui` interface across desktop and WebAssembly with Dark, Light, System, and Auto Day/Night themes, custom frameless title bar, page-fit Print Preview modal, Team Chat & handoffs, and Onboarding.
- `crates/fossbooks-desktop`: 64-bit desktop binary (`fossbooks.exe`) with Outlook draft and per-user Microsoft Graph OAuth PKCE invoice emailing, Local Active Directory sync, and automatic tray launcher startup.
- `crates/fossbooks-launcher`: Single-instance Windows tray companion and updater (`fossbooks-launcher.exe`) checking `https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json`, verifying SHA-256 hashes and pinned Authenticode signatures before updating.
- `crates/fossbooks-brand-studio`: Standalone white-label branding SDK GUI and CLI packager (`fossbooks-brand-studio.exe`) with artwork color palette extraction, multi-resolution `.ico` generation, and rebranded ZIP/installer builders.
- `crates/fossbooks-setup`: Self-contained Windows installer (`FOSSBooks-Setup-27.001.004-x64.exe`) bundling signed executables, `.fbw` file association, shortcuts, and opt-in Windows startup (`HKCU\...\Run`).
- `crates/fossbooks-web`: WebAssembly frontend (`wasm32-unknown-unknown`) running `fossbooks-ui` in the browser.

## Download & Quick Start (Windows x64 & Debian / Ubuntu)

### One-Line Install and Launch (via Gantry)

`fossbooks-launcher` is powered by [Gantry](https://github.com/sworrl/Gantry) (`v0.3.0`) and verifies SHA-256 checksums before install:

**Windows (PowerShell)**:

```powershell
$env:GANTRY_REPO="sworrl/FOSSBooks"; irm https://raw.githubusercontent.com/sworrl/Gantry/main/scripts/install.ps1 | iex
```

**Debian / Ubuntu Linux**:

```bash
curl -fsSL https://raw.githubusercontent.com/sworrl/Gantry/main/scripts/install.sh | bash -s -- --repo sworrl/FOSSBooks
```

To install `fossbooks`, `fossbooks-db`, and `fossbooks-launcher` as `.deb` packages via `apt`:

```bash
curl -fsSL https://raw.githubusercontent.com/sworrl/Gantry/main/scripts/install.sh | bash -s -- --repo sworrl/FOSSBooks --deb
```

1. Download `FOSSBooks-Setup-27.001.004-x64.exe`, Debian `.deb` packages (`fossbooks`, `fossbooks-db`, `fossbooks-launcher`), or standalone binaries from [Releases](https://github.com/sworrl/FOSSBooks/releases/latest).
2. Run setup to install `fossbooks.exe`, `fossbooks-db.exe`, and `fossbooks-launcher.exe` into `%LOCALAPPDATA%\Programs\FOSSBooks`.
3. Open **Onboarding & URD**, pick your industry edition, and click `Create Fresh Urðarbrunnr DB` (or import a QuickBooks `.IIF` / `QBXML` export).
4. To explore sample data immediately without touching disk setup:
   ```powershell
   fossbooks.exe --standalone-demo
   ```
5. `FOSSBooks Launcher` pulls update manifests from `https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json`.
6. Optional parallel QB sync stays off by default; enable it only by passing `--piparr-url http://<host>:<port>` or setting `FOSSBOOKS_PIPARR_URL`.

## Build from Source

Prerequisites:
- Rust stable toolchain (`1.80+`, Windows `x86_64-pc-windows-gnu` or `msvc`, plus `wasm32-unknown-unknown` target for `fossbooks-web`)
- Python 3 + Pillow (for regenerating branding icons and documentation charts)

```powershell
cargo test --workspace
cargo check -p fossbooks-web --target wasm32-unknown-unknown
cargo run -p fossbooks-desktop -- --standalone-demo
```

To build, sign, and package the Windows release bundle under `dist/`:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\publish-release.ps1
```

## Architecture & Cleanroom Specs

- [docs/ONBOARDING.md](docs/ONBOARDING.md)
- [docs/BRANDING_SDK.md](docs/BRANDING_SDK.md)
- [docs/cleanroom-spec/01-installer-and-architecture-inventory.md](docs/cleanroom-spec/01-installer-and-architecture-inventory.md)
- [docs/cleanroom-spec/02-qbw-format-and-qbdbmgrn-protocol.md](docs/cleanroom-spec/02-qbw-format-and-qbdbmgrn-protocol.md)
- [docs/cleanroom-spec/03-wholesale-manufacturing-spec.md](docs/cleanroom-spec/03-wholesale-manufacturing-spec.md)
- [docs/cleanroom-spec/04-rust-storage-and-gui-tradeoffs.md](docs/cleanroom-spec/04-rust-storage-and-gui-tradeoffs.md)

## License

Licensed under `AGPL-3.0-or-later` (see [LICENSE](LICENSE) and `Cargo.toml`).
