# FOSSBooks 27

FOSSBooks (`27.001.004`) is a 64-bit pure-Rust accounting, wholesale distribution, and light manufacturing suite built as an on-premise replacement for legacy 32-bit QuickBooks Enterprise Desktop setups.

It keeps the dense keyboard-first workflow of QuickBooks Enterprise Manufacturing & Wholesale while moving storage, multi-user concurrency, PDF/print rendering, identity sync, and auto-updates onto a modern 64-bit Rust stack.

## Screenshots

### Home Workflow (Dark & Light Themes)
![FOSSBooks Home Dark](docs/screenshots/home-dark.png)
![FOSSBooks Home Light](docs/screenshots/home-light.png)

### Invoices, Print Preview & Reports
![FOSSBooks Create Invoice](docs/screenshots/invoice-dark.png)
![FOSSBooks Print Preview](docs/screenshots/print-preview-dark.png)
![FOSSBooks Report Center](docs/screenshots/reports-dark.png)

### FOSSBooks Launcher (System Tray & GitHub Releases Updater)
![FOSSBooks Launcher](docs/screenshots/launcher.png)

## Components

- `crates/fossbooks-core`: Fixed-point `Money(i64)` cents, double-entry general ledger posting and validation (`post_invoice`, `post_receive_payment`, `save_sales_order`, `save_purchase_order`, `post_bill`, `pay_bills`, `post_check`, `post_deposit`, `adjust_inventory`, `build_assembly`, `post_journal_entry`), UOM conversions, BOM assemblies, and 15 built-in financial/wholesale/inventory reports (`Profit & Loss`, `Balance Sheet`, `Trial Balance`, `A/R & A/P Aging`, `Inventory Valuation & Reorder`, `Open Sales Orders`).
- `crates/fossbooks-urd`: Urðarbrunnr v2 encrypted storage engine backed by `redb` (copy-on-write B-tree), Windows DPAPI machine-scope master key (`D:P(A;;FA;;;SY)(A;;FA;;;BA)`), HKDF-SHA512 subkeys, XChaCha20-Poly1305 AEAD records, SHA-512 hash-chained audit ledger, decrypt-verified backups, QuickBooks `.IIF` / QBXML importer, and standalone onboarding.
- `crates/fossbooks-proto`: Shared RPC protocol, length-prefixed framing, and Fjölsviðr HMAC-SHA512 request signing with replay protection.
- `crates/fossbooks-db`: Multi-user database server daemon (`fossbooks-db.exe`) serving local Windows RDS sessions over Named Pipe (`\\.\pipe\fossbooks-db`), Linux/macOS sessions over Unix domain socket, LAN workstations over signed TCP (`127.0.0.1:24840`), and browser clients over HTTP/JSON-RPC + WebSocket (`127.0.0.1:24841`).
- `crates/fossbooks-print`: Deterministic 72pt vector layout engine emitting real PDF 1.4 documents and printing directly to Windows printers via Win32 GDI (`winspool.drv` + EMF/GDI, supporting checks, invoices, sales orders, purchase orders, pick lists, customer statements, and multi-page financial reports).
- `crates/fossbooks-ui`: Single `egui` interface shared between native desktop and WebAssembly, with Dark / Light / System / Auto Day-Night themes, custom frameless title bar, centered page-fit Print Preview modal, Team Chat & record handoffs, and Company Onboarding.
- `crates/fossbooks-desktop`: 64-bit native desktop binary (`fossbooks.exe`) with Outlook draft and per-user Microsoft Graph OAuth PKCE invoice emailing, Local Active Directory sync, and automatic system tray launcher startup.
- `crates/fossbooks-launcher`: System tray companion and updater (`fossbooks-launcher.exe`) consuming GitHub Releases (`https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json`), verifying SHA-256 checksums and pinned Authenticode signatures before applying updates, with single-instance tray management and opt-in Windows startup (`HKCU\...\Run`).
- `crates/fossbooks-setup`: Self-contained 64-bit Windows installer (`FOSSBooks-Setup-27.001.004-x64.exe`) bundling signed executables, company file association (`.fbw`), shortcuts, and opt-in Windows startup configuration.
- `crates/fossbooks-web`: WebAssembly frontend (`wasm32-unknown-unknown`) rendering the shared `fossbooks-ui` in a browser.

## Download & Install (Windows x64)

1. Download the signed installer (`FOSSBooks-Setup-27.001.004-x64.exe`) or standalone binaries from [Releases](https://github.com/sworrl/FOSSBooks/releases/latest).
2. Run setup to install `fossbooks.exe`, `fossbooks-db.exe`, and `fossbooks-launcher.exe` into `%LOCALAPPDATA%\Programs\FOSSBooks`.
3. `FOSSBooks Launcher` automatically pulls release manifests from:
   `https://github.com/sworrl/FOSSBooks/releases/latest/download/releases.json`
4. To run the standalone demo locally without any external connector or server setup:
   ```powershell
   fossbooks.exe --standalone-demo
   ```
5. To connect an optional external live bridge / mirror server, pass `--piparr-url http://<host>:<port>` or set `FOSSBOOKS_PIPARR_URL` (read-only vetting guard stays enabled unless explicitly unlocked).

## Build from Source

Prerequisites:
- Rust stable toolchain (`1.80+`, Windows `x86_64-pc-windows-gnu` or `msvc`, plus `wasm32-unknown-unknown` target for `fossbooks-web`)
- Python 3 + Pillow (for regenerating branding icons)

```powershell
cargo test --workspace
cargo check -p fossbooks-web --target wasm32-unknown-unknown
cargo run -p fossbooks-desktop -- --standalone-demo
```

To build, sign, and package a Windows release bundle under `dist/`:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File scripts\publish-release.ps1
```

## Architecture & Cleanroom Specs

Architecture notes and cleanroom research live under `docs/cleanroom-spec/`:

- [01-installer-and-architecture-inventory.md](docs/cleanroom-spec/01-installer-and-architecture-inventory.md)
- [02-qbw-format-and-qbdbmgrn-protocol.md](docs/cleanroom-spec/02-qbw-format-and-qbdbmgrn-protocol.md)
- [03-wholesale-manufacturing-spec.md](docs/cleanroom-spec/03-wholesale-manufacturing-spec.md)
- [04-rust-storage-and-gui-tradeoffs.md](docs/cleanroom-spec/04-rust-storage-and-gui-tradeoffs.md)

## License

Licensed under `GPL-3.0-or-later` (see `Cargo.toml`).
