# QBW File Format, Encryption, and QBDBMgrN Protocol

Findings from static inspection of `QBDBMgrN.exe`, `dbserv17.dll`, `dbrsa17.dll`, `dbmngr.dat`, `DatabaseManager.DLL`, `QBCFMonitorService.exe`, `QBDBPortFinder.DLL`, `QBServerUtilityMgr.exe`, `DBManagerExe.exe`, and the bundled sample/template files.

## What `QBDBMgrN.exe` Actually Is

`QBDBMgrN.exe` (142,960 bytes, x64) is a thin launcher for SAP SQL Anywhere `dbsrv17.exe` (build `17.0.4.2182`). Its only imports are `dbserv17.dll` and `KERNEL32.dll`, and its internal PDB path is `p:\obj\nt_ms_amd64_p\dbsrv17.pdb`.

`dbmngr.dat` (328 bytes, Base64 after an Intuit `AQAg...=` signature header) decodes to the exact startup and shutdown template:

```ini
[StartUp-4]
ServerEngine=QBDBMgrN.exe
StartString= -n %s -qs -m -gd ALL -gk all -gp 4096 -gm 20 -gu all -tl 0 -ch %s -c %s  -x tcpip(PORT=%s;) -ti 0  
Version=179
[ShutDown-4]
StopString=EngineName=%s
```

`DatabaseManager.DLL` also contains a second launch string template:

```text
%s -n %s -qs -gd ALL -gk all -gp 4096 -gu all %s %s -x tcpip(BroadcastListener=NO;port=%d) -ti 0 -ec simple
```

What each flag establishes:
- `-n %s`: SQL Anywhere server engine name (built by `DBMgr::DBManager::BuildServerName`).
- `-gp 4096`: fixed 4,096-byte database page size.
- `-m`: truncate transaction log on checkpoint (when used from `dbmngr.dat`).
- `-gm 20`: max 20 connections in the `dbmngr.dat` template (enterprise multi-user runs higher or overrides per configuration).
- `-gd ALL -gk all -gu all`: permit all authenticated database users to start/stop databases, stop the server, and access `utility_db`.
- `-tl 0 -ti 0`: liveness and idle timeouts disabled so clients are not dropped mid-session.
- `-x tcpip(BroadcastListener=NO;port=%d)`: TCP/IP listener with UDP broadcast listener disabled.
- `-ec simple`: simple wire-level obfuscation rather than TLS (`-ec tls`).

## Multi-User Discovery, `.nd` Files, and `QBDBPortFinder`

1. **Port discovery (`QBDBPortFinder.DLL` and `QBCFMonitorService.exe`)**:
   - `QBCFMonitorService.exe` hosts `StartQBDBPortFinder` / `StopQBDBPortFinder` from `QBDBPortFinder.DLL` and adds Windows Firewall exceptions (`HNetCfg.FWOpenPort`) for `QBCFMonitorService` and `QBDBMgrN`.
   - `QBDBPortFinder.DLL` reads/writes `SOFTWARE\Intuit\DBMgr` in the registry and runs a TCP listener handling opcodes for `GetServerPort`, `SetServerPort`, and `FixNDFileAndPermissions`.
   - `QBServerUtilityMgr.exe` tracks folder lists in `\Intuit\QuickBooks DB Server Manager\QBDBSrvMgrFolderList.xml` and scans folders to start hosting and rewrite `.nd` files.
2. **`.nd` (Network Data) sidecar files**:
   - Strings in `DatabaseManager.DLL` confirm the `.nd` key/value structure written by `DBMgr::IDBFileMgr::WriteNetworkDataFile`:
     `ServerIP`, `EngineName`, `DBName`, `ServerPort`, `ServerName`, `FilePath`, `FileMode`, `FileConnectionGuid`.
3. **Client connection strings**:
   - `DatabaseManager.DLL` opens `.qbw` files over ESQL/ODBC (`dblib17.dll`) using:
     `UID="%s";PWD="%s";DBF=%s;CommLinks="ShMem,tcpip(IP=%s;DOBROADCAST=NONE;port=%d)";ServerName=%s;DBN=%s;CharSet=none`
   - Local single-user/utility operations use `ShMem` or `uid=dba;pwd=sql;dbn=utility_db;eng=%d;start=%s -Q -gp 4096;autostop=yes;con=MainConnection`.
4. **`.tlg` (Transaction Log) sidecar**:
   - SQL Anywhere write-ahead transaction log paired with the `.qbw` database. `DatabaseManager.DLL` explicitly checks synchronization (`The TLG file is missing`, `The TLG file is not in sync with the database`) and renames/truncates it during backups (`BackupTransactionLogFile`).

## Sample Files in the Installer and `.qbw` Encryption Findings

`Data1.cab` does NOT ship an already-built `.qbw` SQL Anywhere binary database. Instead:
- `SAMPLE_PRODUCT-BASED BUSINESS.BPW` (143,006 bytes) and `SAMPLE_SERVICE-BASED BUSINESS.BPW` (137,265 bytes) are flat ASCII text/record files (starting with `Checking`), with Shannon entropy 1.34 to 1.37 bits/byte.
- `sample_product-based business.cfp` and `sample_service-based business.cfp` (140,437 bytes each) are legacy setup profiles (`sample_product-based business.qbw` header), entropy 1.14 to 1.15 bits/byte.
- `Data\StarterFiles.dat` (607,366 bytes) and `Data\BusType.dat` / `Data\UOMConversions.dat` / `Data\Reports.dat` / `Data\AppDef.dat` use a 4-byte header (`22 00 00 1a \n \r`), an `AQAB...=` signature prefix, and a Base64-encoded UTF-8 XML payload.

For `.qbw` encryption and authentication, `DatabaseManager.DLL`, `dbserv17.dll`, and `dbrsa17.dll` show two distinct layers:
- **SQL Anywhere engine layer**: `DatabaseManager.DLL` has 0 occurrences of `DBKEY` and 0 occurrences of `ENCRYPTION_KEY`, and launches `QBDBMgrN` with `-ec simple`. `dbserv17.dll` and `dbrsa17.dll` support SQL Anywhere AES/FIPS page encryption (`sa.db.security.aes`), so whether a given live `.qbw` has page-level encryption enabled must be verified against a real `.qbw` header.
- **QuickBooks application crypto and auth layer**: `DatabaseManager.DLL` enforces database user credentials (`QBAdminGroup`, `UID`/`PWD` transformed before passing to SQL Anywhere) and implements application-level Windows CNG encryption (`AES256CNGEncryption@SCE`, `CNGGCMEncrypt`, `RSAAES256CNGEncryption@SCE`, `BCryptEncrypt`) backed by tables `abmc_admin_keys`, `abmc_admin_master_key`, `abmc_master_key`, `abmc_key_permissions`, and `abmc_tsafe`.
- **Internal schema**: 67 `abmc_*` table names were extracted directly from `DatabaseManager.DLL` (plus 2 assembly-graph tables in `DMInventory.DLL`), showing separate `*_internal` and `*_user` tables for accounts, customers, vendors, items, and `*_header` / `*_lineitem` pairs for every transaction type, plus `abmc_transaction_link`, `abmc_audit_event`, `abmc_audit_header`, `abmc_audit_lineitem`, and `abmc_opaque_storage`.

## Clean-Room Feasibility Verdict

1. **Direct `.qbw` binary read/write in Rust without SAP SQL Anywhere**:
   - Writing directly to a live `.qbw` from custom Rust page-manipulation code is high-risk. SAP SQL Anywhere 17 clustered page internals, B-tree/free-space maps, `.tlg` log sequence sync, and Intuit's `abmc_transaction_link` / audit / CNG key invariants are undocumented. One misaligned page or missed `abmc_*` link corrupts the company file.
   - Read-only decoding of a `.qbw` offline copy is possible ONLY if page-level AES is not active on the `.qbw` file (and still requires reconstructing SQL Anywhere 17 table-page layouts plus Intuit's `abmc_*` column encodings and CNG key unwrap).
2. **`QBDBMgrN` wire-protocol emulation**:
   - Emulating `QBDBMgrN` so `QBW.EXE` thinks a Rust process is `dbsrv17` requires re-implementing SQL Anywhere's proprietary CmdSeq TCP protocol (`-ec simple` framing, SQL parser, stored procedures, ODBC/ESQL result sets, and `QBDBPortFinder` opcodes). That is essentially building a full SAP SQL Anywhere clone just to keep `QBW.EXE` alive, when the whole goal is replacing `QBW.EXE`.
3. **Practical path using `piparr` Urðarbrunnr**:
   - An external `QBXMLRP2` connector on the RDS host can backfill the 20-entity history into Urðarbrunnr and stay current in real time.
   - Importing from Urðarbrunnr (and upgrading Urðarbrunnr into a multi-user Rust store, or verifying a `.qbw` offline copy's page-0 header) gives 100% lossless business objects (with `ListID`, `TxnID`, `EditSequence`, line items, and linked transactions) without risking `.qbw` corruption.

## Optional Read-Only WinRM Sampling Checklist (`QB-RDS-HOST`)

Before touching any `.qbw` parser code, these read-only commands on a Windows RDS host would close the remaining unknowns from offline installer analysis (without copying or modifying production `.qbw` data):

1. Check live `QBDBMgrN` service `PathName` and listening TCP ports:
   `Get-CimInstance Win32_Service -Filter "Name LIKE 'QB%'" | Select-Object Name, State, PathName`
   `Get-NetTCPConnection -State Listen | Where-Object { $_.OwningProcess -in (Get-Process QBDBMgrN,QBCFMonitorService -ErrorAction SilentlyContinue).Id }`
2. Read the `.nd` sidecar file next to a company `.qbw` (plaintext config, not company data):
   `Get-Content "Q:\QB_DATA\Company.qbw.nd"`
3. Read ONLY the first 4,096 bytes (page 0 header) of a copy/backup `.qbw` to confirm SQL Anywhere page version and whether AES page-level encryption is off or on (zero customer/financial rows in page 0).

## Cleanroom Scope Note

Phase 2 proceeds strictly against offline Enterprise 24 cleanroom analysis and open schemas; no proprietary company files or credentials are stored in this repository.
