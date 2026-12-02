# Installer and Architecture Inventory

Static recon of `QuickBooksEnterprise24.exe` (1,142,340,856 bytes) from Downloads. Nothing in the installer was executed; everything below comes from passive 7-Zip extraction, read-only MSI table queries, and PE header/string inspection.

## Installer Container and MSI Identity

- Outer wrapper: 32-bit x86 PE SFX (`Setup.exe`, version `5.01`, linker `10.0`) with an embedded 7-Zip `0.4` LZMA2/BCJ solid archive starting at offset `531,456` (`1,141,798,961` bytes packed, `1,229,199,172` bytes unpacked across 202 files).
- Main payload: `QBooks\QuickBooks.msi` (`55,762,944` bytes) and `QBooks\Data1.cab` (`820,895,886` bytes, MS-CAB `LZX:21`, 3,213 archive entries).
- `Setup.ini` identity: `Product=QuickBooks Enterprise Solutions 24.0`, `SKU=CDBEL`, `Version=34`.
- MSI `Property` values:
  - `ProductName = QuickBooks`
  - `QBFULLNAME = QuickBooks Enterprise Server 24.0`
  - `ProductVersion = 34.0.4022.3401`
  - `QBINTERNALPRODUCTVERBEL = 24.0`, `QBINTERNALPRODUCTYEAR = 2024`, `QBMAJORVERSION = 23`
  - `ProductCode = {FD83301B-E84F-4F0C-9B4B-350E05846A90}`
  - `UpgradeCode = {63826B08-756F-4ED4-B4B0-E12F4339ABCD}`
  - `ENTERPRISESERVER = 1`, `FULLENTERPRISESERVER = 1`
- MSI table counts: 185 tables, 209 properties, 230 features, 5 `ServiceInstall` rows, 7,554 file entries totaling 2,189.8 MB uncompressed.
- Top file extensions in MSI `File`: `.gif` (2,074), `.dll` (1,177), `.png` (1,015), `.pdf` (491), `.htm` (376), `.html` (287), `.jpg` (232), `.wtf` (151), `.js` (121), `.xml` (120), `.sys` (109), `.exe` (95), `.uct` (94), `.qst` (93), `.bmp` (91).

## 64-bit vs 32-bit PE Audit

QuickBooks Enterprise 24.0 (`34.0D R2`) installs its main binaries under `Program Files 64\Intuit\QuickBooks Enterprise Solutions 24.0\` and `Common64\Intuit\QuickBooks\`. The core desktop client, core DLLs, and SQL Anywhere 17 server are native 64-bit (`x64`), with legacy 32-bit (`x86`) and .NET components kept alongside them.

| Binary | Arch | Subsystem | .NET | Size (bytes) | Version / Notes |
|---|---|---|---|---|---|
| `QBW.EXE` | x64 | Windows GUI | No | 1,679,480 | `34.0D R2`, Intuit Inc. |
| `QBWEnterprise.exe` | x64 | Windows GUI | No | 1,001,592 | `34.0D R2` launcher stub |
| `QBWEnterpriseWholesale.exe` | x64 | Windows GUI | No | 1,001,592 | Byte-for-byte identical to `QBWEnterprise.exe` |
| `QBWMain.DLL` | x64 | Windows GUI | No | 7,533,680 | `34.0D R2`, main UI/app shell |
| `QBWIN32.DLL` | x64 | Windows GUI | No | 46,687,352 | `34.0D R2`, core engine despite the `32` filename |
| `DatabaseManager.DLL` | x64 | Windows GUI | No | 12,511,352 | SQL Anywhere client/connection pool/schema manager |
| `QBDBMgrN.exe` | x64 | Windows GUI | No | 142,960 | `17.0.4.2182 (64-bit)` SAP SE (`dbsrv17.exe`) |
| `QBDBMgr.exe` | x64 | Windows GUI | No | 142,960 | `17.0.4.2182 (64-bit)` SAP SE (Personal Server) |
| `x32\QBDBMgr.exe` | x86 | Windows GUI | No | 131,184 | `17.0.4.2182 (32-bit)` SAP SE |
| `DBManagerExe.exe` | x64 | Windows CUI | No | 130,160 | `34.0 R2`, imports `DatabaseManager.dll` |
| `dbserv17.dll` | x64 | Windows GUI | No | 13,656,488 | `17.0.4.2182 (64-bit)`, SQL Anywhere Server engine |
| `x32\dbserv17.dll` | x86 | Windows GUI | No | 9,567,144 | `17.0.4.2182 (32-bit)` |
| `dblib17.dll` | x64 | Windows GUI | No | 1,030,056 | `17.0.4.2182 (64-bit)`, ESQL interface |
| `dbrsa17.dll` | x64 | Windows GUI | No | 2,296,232 | `17.0.4.2182 (64-bit)`, RSA/OpenSSL/AES library |
| `dbtool17.dll` | x64 | Windows GUI | No | 1,773,480 | `17.0.4.2182 (64-bit)`, DB utilities |
| `dbcon17.dll` | x64 | Windows GUI | No | 528,296 | `17.0.4.2182 (64-bit)`, ODBC/connection dialogs |
| `Sap.Data.SQLAnywhere.v4.5.dll` | x86 | Windows CUI | Yes | 2,404,264 | `17.0.4.2182 (32-bit)` ADO.NET provider |
| `QBCFMonitorService.exe` | x64 | Windows GUI | Yes | 51,312 | `34.0.4022.x`, Common64, monitors company files and firewall |
| `QBServerUtilityMgr.exe` | x64 | Windows GUI | Yes | 333,936 | `34.0.4022.x`, Common64, DB Server Manager GUI |
| `QBDBPortFinder.DLL` | x64 | Windows GUI | No | 46,200 | `34.0 R2`, Common64, TCP port discovery RPC |
| `DBRepairCore.dll` | x64 | Windows CUI | Yes | 20,592 | `34.0.4022.x`, Common64 |
| `QBCFOptimizer.dll` | x86 | Windows CUI | Yes | 71,792 | `1.0.0.x` |
| `QBWCFService.dll` | x86 | Windows CUI | Yes | 23,160 | `34.0.4022.x`, `net.pipe://qbwcfservice/` |
| `QBAdvWarehouseManager.dll` | x86 | Windows CUI | Yes | 1,388,664 | `1.0.0.x`, `QBAdvInventoryManager` |
| `DBUnloadHelper.dll` | x64 | Windows GUI | No | 24,184 | `34.0D R2` |
| `QBXMLRP.dll` | x64 | Windows GUI | No | 1,313,400 | `34.13 R340`, SDK request processor |
| `QBXMLRP2.dll` (Common64) | x64 | Windows GUI | No | 2,252,408 | `34.13 R340`, SDK v2 x64 |
| `QBXMLRP2.dll` (Common) | x86 | Windows GUI | No | 1,935,984 | `34.13 R340`, SDK v2 x86 (what 32-bit COM workers call) |

Legacy SQL Anywhere versions are also still bundled for peripheral components:
- SQL Anywhere 11 (`dbodbc11.dll`, `dblgen11.dll`, `dbicu11.dll`) under `Common64\Intuit\QB SQL Anywhere\` (and `x64\` subfolder) and `Sync\`.
- Sybase 10 (`dbcon10.dll`, `dblib10.dll`, `dbmlsync.exe`, `dbtool10.dll`) under `Common64\Intuit\Sync\Sybase10\` and `ConnectedServicesProtocolHandler\Sybase10\`.
- Sybase 8 and 9 (`dblib8.dll`, `dblib9.dll`, `dbcon8.dll`) under `Common\Intuit\QBPOSSDKRuntime\`.

## Windows Services in MSI `ServiceInstall`

Five services are registered directly via `ServiceInstall`:

1. `QBFCService` (`Intuit QuickBooks FCS`, manual start `3`, `QBFCService` component).
2. `QBWCMonitor` (`QuickBooks WebConnector Monitoring Service`, auto start `2`).
3. `QBVSS` (`QBIDPService`, Intuit Data Protect, auto start `2`, `QBCommon_OLBU64_QBIDPService.exe`).
4. `QBUpdateMonitorService` (auto start `2`).
5. `QBCFMonitorService` (`QuickBooks Company File Monitoring Service`, auto start `2`, `QB_SERVER_COMMON_QBCFMonitorService.exe`).

`QBDBMgrN` (the `QBDBMgrN.exe` service) is not in `ServiceInstall`. Strings in `DatabaseManager.DLL` (`DBMgr::DBManager::CreateDBServiceAndDBUser`, `DBMgr::DBManager::VerifyDBUserAndStartDBService`) and MSI `CustomAction` entries (`UpdateQBServiceProperties`, `SetServerHosting`, `QB_DBR_SETHOST`) show it is created and managed dynamically at setup/runtime.

## Notes on Legacy Artifacts

- `cindexdb.dll` (166,520 bytes) is still shipped alongside SQL Anywhere 17 for legacy C-Index migration/reading.
- `qbw_2GB` and `qbw_4GB` (both 1,669,120 bytes) are PE files that differ by 3 bytes at offset `0x180`-`0x182` and contain `Util::MemoryManagerWin32` symbols; they are leftover 32-bit `LARGEADDRESSAWARE` toggle artifacts carried over in the build tree.
- `qbw.exe.config` binds `qb.iAnywhere.Data.SQLAnywhere` to `Sap.Data.SQLAnywhere.v4.5` and points WCF endpoints at `financialdataaggregation.api.intuit.com` and `eis-e2e.platform.intuit.net`.
