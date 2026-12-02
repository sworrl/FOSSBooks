# FOSSBooks 27 New User & Industry Onboarding Guide

![FOSSBooks Onboarding Screen](screenshots/onboarding-dark.png)

Every new download of FOSSBooks 27 starts clean without external dependencies or QuickBooks already installed. You can either stand up a brand-new encrypted Urðarbrunnr company database for your industry or import existing lists and transactions from a QuickBooks Desktop `.IIF` or `QBXML` export.

## Supported Industry Editions

When creating a fresh database in `Onboarding & URD -> 2. Create Brand-New Company Database`, choose one of seven QuickBooks-compatible industry templates. All seeded General Ledger accounts start at a `$0.00` balance alongside default payment terms (`C.O.D.`, `Net 7`, `Net 14`, `Net 30`), two tax codes (`Non` at `0%` and editable `Tax` at `7.00%`), reporting classes, inventory/work sites, and starter catalog items:

| Edition | GL Accounts | Classes Seeded | Sites Seeded | Starter Items | Built-In Focus |
|---|---:|---|---|---|
| **Manufacturing & Wholesale** | 23 | Wholesale Distribution, Manufacturing | Main Warehouse, Production Floor | Standard Wholesale Case (`WHL-100`), Raw Packaging Stock (`RAW-200`), Freight & Pallet Delivery (`FRT-10`) | Multi-site inventory, BOM assemblies, wholesale lots, freight, and sales reps |
| **Contractor / Construction** | 19 | Residential, Commercial, Service & Warranty | Main Supply Yard, Active Job Site | Field Crew Labor (`LBR-100`), Subcontractor Progress Draw (`SUB-200`), Job Site Material Allowance (`MAT-300`) | Retainage AR/AP, subcontractor tracking, progress billing, and change orders |
| **Retail / Point of Sale** | 18 | In-Store POS, Online & Curbside | Main Storefront, Backroom Stock | Retail Counter Item (`RET-100`), Bundled Gift Pack (`RET-200`), Local Courier Delivery (`DEL-10`) | Storefront cash drawer, merchant settlement clearing, gift cards, and taxable SKUs |
| **Nonprofit (501(c)(3))** | 18 | Program Services, Management & General, Fundraising | Main Office | Unrestricted Contribution (`GIFT-100`), Grant Award Drawdown (`GRT-200`), Workshop Registration Fee (`PRG-300`) | Restricted vs. unrestricted net assets, deferred grants, pledges, and 990 functional classes |
| **Professional Services** | 16 | Client Engagements, Internal Operations | Main Studio / Office | Principal Advisory (`ADV-100`), Monthly Advisory Retainer (`RET-200`), Reimbursable Travel / Expense (`EXP-300`) | Unbilled time/expense WIP, client retainer liability, subconsultants, and pass-through expenses |
| **Accountant / Bookkeeping** | 16 | Tax Compliance, CAS & Bookkeeping, Audit & Advisory | Main Practice Office | Monthly Bookkeeping (`CAS-100`), Business Tax Return (`TAX-200`), CPA Tax Planning (`CPA-300`) | CAS write-ups, tax prep, WIP, client tax escrow, and practice divisions |
| **General Business** | 17 | Operations, Sales & Admin | Main Location | Standard Product SKU (`GEN-100`), Standard Service (`SVC-200`), Shipping and Handling (`SHP-10`) | Balanced GAAP general ledger for product and service SMBs |

## Onboarding Paths

### Path 1: Migrate From QuickBooks Desktop (`.IIF` or `QBXML`)

1. Open `Onboarding & URD` in the left navigation bar.
2. Under **1. Migrate From QuickBooks Desktop**, click `Scan This PC for QuickBooks Files` to locate local `.qbw`, `.iif`, or `.xml` exports, or enter the path to an exported `.IIF` / `QBXML` file directly.
3. Click `Import File -> Urðarbrunnr`.
4. FOSSBooks parses customers, vendors, accounts, items, employees, and invoices into your encrypted `company.fbw` store and checks the SHA-512 audit chain.

### Path 2: Create a Brand-New Company Database

1. Open `Onboarding & URD` -> **2. Create Brand-New Company Database**.
2. Enter your **Company Name** and pick your **QuickBooks / Industry Edition** from the dropdown. The live preview box shows the exact number of GL accounts, classes, sites, and starter items that will be created.
3. Confirm the **Target Urðarbrunnr Data Folder** (defaults to `%LOCALAPPDATA%\FOSSBooks\company_data` on Windows).
4. Click `Create Fresh Urðarbrunnr DB`.
5. FOSSBooks initializes:
   - `company.fbw`: `redb` copy-on-write B-tree store with XChaCha20-Poly1305 AEAD record encryption and an append-only SHA-512 hash-chained audit ledger.
   - `keys/`: machine-scoped Windows DPAPI master key (`D:P(A;;FA;;;SY)(A;;FA;;;BA)`) with HKDF-SHA512 subkeys.

### Path 3: Multi-User RDS / LAN Server & Browser Clients

Single-PC setups can work locally, while multi-user teams run `fossbooks-db.exe`:

- **Windows RDS / Terminal Server**: desktop clients connect over Named Pipe (`\\.\pipe\fossbooks-db`).
- **LAN Workstations**: connect over signed TCP (`127.0.0.1:24840` or your server IP) protected by Fjölsviðr HMAC-SHA512 request signing.
- **Browser (`fossbooks-web`)**: serves the shared UI over HTTP/JSON-RPC + WebSocket (`127.0.0.1:24841`).

Optional parallel QuickBooks outbox bridging (`URD -> QB Outbox`) stays turned off by default for new users and only activates when `--piparr-url` or `FOSSBOOKS_PIPARR_URL` is explicitly passed.

## Day-One Checklist After Creating Your File

1. Review your pre-seeded Chart of Accounts, Classes, Sales Tax rates, and Starter Items under `Lists`.
2. Add customers, vendors, and team members under `Customer Center`, `Vendor Center`, and `Company -> Users & Collaboration`.
3. Configure your default printer or PDF output in `File -> Print Setup`.
4. Check `FOSSBooks Launcher` in the Windows system tray to enable automatic release checks and opt-in startup with Windows (`HKCU\...\Run`).

## Automated Updates via FOSSBooks Launcher

`fossbooks-launcher.exe` runs in the Windows tray and pulls manifests from:

```text
https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json
```

Before swapping any binary (`fossbooks.exe`, `fossbooks-db.exe`, `fossbooks-launcher.exe`, `fossbooks-setup.exe`), the launcher verifies the SHA-256 checksum and Authenticode certificate thumbprint (`1DD591FE302792619448B852E6D30BB4CAB30833`) against pinned expectations.
