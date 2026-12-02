# Rust Storage (Urðarbrunnr v2) and Native GUI Tradeoffs

Decision brief for the storage backend (`fossbooks-db` with Urðarbrunnr encryption) and the Windows Server 2019 RDS desktop UI for 12 to 15 concurrent wholesale accounting users (~500 invoices/day, 1,700+ customers, multi-user all day).

## 1. Matching `piparr`'s Urðarbrunnr Encryption in Rust

In `piparr`, Urðarbrunnr protection rests on five concrete mechanisms verified in `internal/masterkey/seal_windows.go`, `internal/security/auth.go`, `internal/config/config.go`, and `internal/server/server.go`:

1. **Windows DPAPI Machine-Scope Master Key (`seal_windows.go`)**:
   - `CryptProtectData` with `CRYPTPROTECT_UI_FORBIDDEN | CRYPTPROTECT_LOCAL_MACHINE` and domain entropy (`piparr-masterkey-v1`), written to a temp file, locked down via `SetNamedSecurityInfo` with SDDL `D:P(A;;FA;;;SY)(A;;FA;;;BA)` (SYSTEM + Administrators only, inheritance blocked), read back and decrypted to verify identical bytes, then atomically renamed.
2. **Domain-Separated Key Derivation (`security.DeriveKeys`)**:
   - Root secret (`LicenseKey`, 32+ random chars) never leaves the host and is never used directly; HKDF/SHA-512 derives separate subkeys for sessions, HMAC-SHA512 request signing, data encryption, and cache encryption, plus `CachePreviousSecrets` for zero-downtime key rotation.
3. **AEAD Encryption at Rest (`auth.go`)**:
   - ChaCha20-Poly1305 with a 32-byte key derived from SHA-512 (`sha512.Sum512`), random per-message nonce prepended to ciphertext. In Rust (`chacha20poly1305` + `hkdf` + `sha2` crates), upgrade cleanly to XChaCha20-Poly1305 (24-byte nonce removes any random-nonce collision risk across millions of records) or AES-256-GCM (hardware AES-NI on Xeon/EPYC server CPUs).
4. **Tamper-Evident Audit Chain (`server.go`, `ui.go`)**:
   - Every UI view, admin mutation, and data change is appended to a SHA-512 hash-chained ledger (`RecordAccessEvent`, verified by `VerifyAccessChain`).
5. **Encrypted Verified Backups (`server.go`)**:
   - Daily gzipped snapshots (`BackupTo` + `SealBackupFile`), pruned before write, refused if free volume space is below the store's own size (`FreeSpace`), and proven to decrypt back to original bytes before any plaintext temp file is deleted.

All five translate 1:1 into pure Rust crates (`windows-sys` for DPAPI + SDDL, `chacha20poly1305` / `aes-gcm`, `hkdf`, `sha2`, `hmac`, `subtle`, `zstd` or `flate2`).

## 2. Storage Engine Comparison (A2): Can We Use/Upgrade Urðarbrunnr for 12-15 Concurrent Users?

Two facts about `piparr`'s current Go Urðarbrunnr (`BadgerDB` + RAM cache):
- **Why importing from it is great**: `piparr` already sits inside QuickBooks via `QBXMLRP2`, holds the full historical backfill, and updates within seconds of every invoice/order. FOSSBooks can import directly from `piparr` (or share a local sync feed) with zero risk to the live `.qbw`.
- **Why raw BadgerDB / KV alone hits limits for 12-15 accounting users**: `piparr` runs on one server process with an in-memory order index (`refreshOrderCache`) and BadgerDB SSTs underneath. On 2026-09-02 (`internal/server/server.go:7740`), one BadgerDB SST index corrupted on disk during normal operation; the process stayed alive from RAM until the next restart failed to open the store. For multi-user accounting (general ledger double-entry, AR/AP aging, inventory quantities by site/lot, open sales orders, concurrent edits by 15 users), a raw KV store without relational transactions/indexes forces you to hand-roll every secondary index and lock around multi-record postings.

If you want `fossbooks-db` to run its own server daemon (the clean replacement for `QBDBMgrN.exe`) that all 15 clients talk to over mTLS/HMAC-SHA512 RPC, here is how the storage engines inside `fossbooks-db` stack up:

| Option | Pure Rust | Crash / SST Risk | Concurrency (12-15 users, ~500 inv/day) | Accounting Fit (Joins, Sums, Decimal, Indexes) | Effort to Build and Maintain |
|---|---|---|---|---|---|
| **`redb`** (CoW B-tree, single file) | Yes | Very low. Copy-on-Write B-tree, zero background SST compaction. | Plenty of throughput (~500 inv/day is <1 write/min peak). 1 serialized writer, unlimited concurrent snapshot readers inside `fossbooks-db`. | Manual: you maintain every secondary index table (by customer, date, SKU, open AR) in code inside the write txn. Bug in index code = stale reports. | Medium-High. Zero SQL; every report/filter is hand-written Rust table scans + index maintenance. |
| **`fjall`** (LSM-tree, closest to BadgerDB) | Yes | Medium. Multi-file SSTs + background compaction (same family as BadgerDB's 2026-09-02 SST index fault). | High write throughput (overkill for 500 inv/day). Snapshot reads. | Same manual secondary-index problem as `redb`, plus worse point-read / join latency across normalized tables. | High. Worst fit for relational double-entry accounting. |
| **SQLite WAL + AES-256/ChaCha20 page encryption (or encrypted column/blob + OS ACL)** | C core (`rusqlite` bundled) or Rust SQL | Very low in WAL mode (`synchronous=FULL`). Single DB file + `-wal`/`-shm`. | Very fast inside `fossbooks-db` daemon (1 writer + 15 concurrent readers on `Pool` handle 10k+ tx/sec; 500 inv/day is trivial). | Real SQL, foreign keys, `CHECK (debit_sum = credit_sum)` constraints, `INTEGER` cents/micros, zero manual index drift, instant ad-hoc M&W reports. | Low-Medium. Portable single file; easy backup via `sqlite3_backup` API -> `zstd` -> ChaCha20-Poly1305. |
| **PostgreSQL** (managed or bundled) | External C daemon | Very low (MVCC, WAL, battle-tested). | True multi-writer MVCC, `SELECT FOR UPDATE`, row locks for 15+ simultaneous invoice/inventory edits. | Best fit: `NUMERIC(19,4)`, `SERIALIZABLE` / `READ COMMITTED`, `pg_trgm` SKU search, views for all 233 reports. | Medium ops (separate Postgres service + pg_dump -> ChaCha20 seal), lowest app-code bug risk. |

### Concrete Recommendation for A2 ("Urðarbrunnr v2")

- **If strict 100% pure Rust (zero C SQL engine) is a hard rule**: Use **`redb`** inside `fossbooks-db` with an Urðarbrunnr v2 wrapper:
  - One append-only, SHA-512 hash-chained **journal/ledger table** (`u64 seq` + `prev_hash` + XChaCha20-Poly1305 AEAD payload) as the cryptographic source of truth (no SST compaction, CoW B-tree).
  - Deterministic **materialized projection tables** inside the same `redb` write transaction (COA balances, AR/AP open balances, item site quantities) + an integrity command that can rebuild every projection from the hash-chained journal if ever needed.
  - Because writes are ~500 invoices/day (~0.01 writes/sec average, maybe 2-5 writes/sec burst), `redb`'s single-writer transaction model will not bottleneck 15 users inside `fossbooks-db`.
- **If a C dependency inside `fossbooks-db` is acceptable for reliability and reporting**: Use **SQLite WAL** (with bundled `libsqlite3` + SQLCipher/VFS ChaCha20 page encryption or column-level AEAD) OR **PostgreSQL** as the relational engine, paired with the exact same **Urðarbrunnr SHA-512 hash-chained audit table** and **DPAPI-sealed master key + encrypted verified backups**. For 233 M&W reports and multi-warehouse/lot inventory, SQL prevents an entire class of hand-rolled secondary-index bugs.

Both designs put `StorageEngine` behind a clean Rust trait in a dedicated `fossbooks-db` crate so `piparr` can push/sync updates directly into Urðarbrunnr v2.

## 3. Pure Rust Native GUI Comparison (A3) on Windows Server 2019 RDS

A typical deployment runs 12 to 15 concurrent users on a Windows Server 2019 RDS host (typically no discrete GPU per session, software rendering over RDP). Memory usage and keyboard data-entry speed matter more than web animations.

| Framework | RAM per RDS Session (15 users total) | Rendering on GPU-less Windows Server 2019 RDP | Table / Accounting Form Ergonomics | Idle CPU on 15 Sessions | Licensing / Maturity Notes |
|---|---|---|---|---|---|
| **Tauri 2 (WebView2)** | ~250-500 MB/user (**3.75-7.5 GB** for 15 users) | Edge WebView2 multi-process (`msedgewebview2.exe` x 4-6 processes per user). Works over RDP, heavy RAM. | Easy HTML/CSS tables (TanStack Table), print-to-PDF via browser. | Low when idle, spikes on DOM re-renders. | Great for 1-3 local desktop users (`artcraft_linux`), heavy tax on a shared RDS host. |
| **`iced`** (pure Rust, Elm architecture) | ~40-90 MB/user (**0.6-1.35 GB** for 15 users) | Ships **`tiny-skia` pure-CPU software renderer** fallback (`wgpu` or `tiny-skia`). Works cleanly over RDP with zero OpenGL/DX12 driver issues. | Native multi-window (`iced::daemon`, critical for QB-style open Invoice + Customer Center + Item List at once). Built-in table/grid ecosystem is thinner, so you write a crisp custom data-grid/register widget once. | **0% idle CPU** (event-driven retained/reactive redraw). | MIT license, 100% pure Rust, actively used in System76 COSMIC. |
| **`egui` / `eframe`** (immediate mode) | ~30-80 MB/user (**0.45-1.2 GB** for 15 users) | Defaults to OpenGL (`glow`) or `wgpu`! On GPU-less Server 2019 RDP, OpenGL falls back to Microsoft GDI Generic 1.1 (breaks modern shaders) unless bundled with Mesa `llvmpipe` or configured for `wgpu` DX12 WARP (`dx12` software adapter). | Strongest existing Rust table crates (`egui_extras::TableBuilder`), dockable MDI-like tabs (`egui_dock`), fast form prototyping. Keyboard Tab/Enter focus order requires deliberate care in immediate mode. | Near 0% in reactive mode (`eframe` repaints only on input/events, never spin-loop). | MIT/Apache-2.0. Great productivity if RDP WARP/software backend is tested early on the RDS host. |
| **`Slint`** | ~25-60 MB/user (**0.38-0.9 GB** for 15 users) | Built-in **pure-CPU software renderer** (`slint` software backend) designed for embedded/headless/RDP. Crisp text and HiDPI scaling. | Declarative `.slint` UI markup + Rust logic, solid Tab/focus navigation and accessibility. Fewer off-the-shelf complex accounting grid widgets than `egui`. | **0% idle CPU** (reactive). | **Licensing catch**: Royalty-free GPLv3 for open source, OR paid commercial license if closed/proprietary; Royalty-Free desktop option requires attribution. |

### Printing, Invoices, and Checks in Pure Rust

Do NOT rely on HTML/WebView `window.print()` for checks, packing slips, and invoices. In pure Rust:
- Generate exact, deterministic vector PDFs in-process using **`typst`** (as a Rust library) or **`krilla`** / **`printpdf`** (exact millimeter/point coordinates for pre-printed check stock, packing lists, and wholesale invoices), and send directly to Windows printers via `winspool.drv` (`windows-sys` `StartDocPrinterW` / `WritePrinter`) or PDF preview.

### Concrete Recommendation for A3

- **Best pure-Rust fit for 15 RDS sessions**: **`iced`** (with `tiny-skia` software renderer enabled for RDP safety and `iced::daemon` for QuickBooks-style multi-window forms) **OR** **`egui` (`eframe` + `wgpu` DX12 WARP software fallback verified on the RDS host + `egui_dock`)**.
- If you want the fastest path to dense QuickBooks-style multi-line invoice grids, register ledgers, and split panes, **`egui` (`eframe` + `egui_extras` + `egui_dock`)** gets you there fastest once we verify the `wgpu`/WARP software adapter on Server 2019 RDP in a 20-line smoke binary. If you want zero GPU-driver risk out of the box with native multi-window OS windows, pick **`iced`** (`tiny-skia`).
- Also note: keeping all business logic and state in `fossbooks-db` over a clean local RPC/API means you can even pair the native Rust desktop client (for the 12-15 RDS power users) with a lightweight local web admin/read-only view later without rewriting the accounting engine.

## 4. Locked Phase 2 Architecture

- **Storage (`fossbooks-urd`)**: Pure Rust `redb` copy-on-write B-tree single-file `.fbw` store with Windows DPAPI machine-scope master key (`D:P(A;;FA;;;SY)(A;;FA;;;BA)`), HKDF-SHA512 subkeys, XChaCha20-Poly1305 AEAD records, SHA-512 hash-chained audit ledger, deterministic materialized projection tables rebuilt in the same ACID write transaction, and `flate2` + XChaCha20 decrypt-verified backups.
- **Server (`fossbooks-db`)**: Multi-user daemon serving Windows Named Pipe (`\\.\pipe\fossbooks-db`) for same-host RDS sessions (80% workload), Unix domain socket for Linux/macOS local sessions, HMAC-SHA512 signed TCP for standalone Win11/Linux/macOS workstations (20% workload), and Axum HTTP/JSON-RPC + WebSocket + static WASM WebUI so browser users see the exact same 1:1 UI.
- **UI (`fossbooks-ui` + `fossbooks-desktop` + `fossbooks-web`)**: Single pure-Rust `egui` UI compiled both to a 64-bit native desktop binary (`eframe`, reactive repainting for 0% idle CPU) and to `wasm32-unknown-unknown` for the Web UI, keeping the 1:1 QuickBooks Enterprise 24 Wholesale & Manufacturing look and keyboard flow identical across every client.
