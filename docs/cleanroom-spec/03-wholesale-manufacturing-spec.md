# Wholesale and Manufacturing Edition Spec

What QuickBooks Enterprise Solutions: Manufacturing and Wholesale Edition (`belwholesale`) actually changes over the base Enterprise product, based on the extracted installer binaries, XML/DAT definitions, and a reference `piparr` Urðarbrunnr schema.

## What `QBWEnterpriseWholesale.exe` Actually Is

`QBWEnterpriseWholesale.exe` (1,001,592 bytes) and `QBWEnterprise.exe` (1,001,592 bytes) have 0 byte differences. Every industry launcher (`QBWEnterpriseAccountant.exe`, `QBWEnterpriseContractor.exe`, `QBWEnterpriseNonprofit.exe`, `QBWEnterpriseProfessional.exe`, `QBWEnterpriseRetail.exe`, `QBWEnterpriseWholesale.exe`) is the exact same stub binary. It checks its own executable name and launches `QBW.EXE` with `/Fwholesale` or `/Fbelwholesale`.

All Enterprise editions share the same double-entry accounting engine (`QBWIN32.DLL`, `txncore.DLL`, `qblist32.DLL`, `qbtxn32.DLL`). The Wholesale and Manufacturing edition is a configuration profile plus unlocked workflow/report/inventory components:

1. MSI feature tree (`belwholesale`, `Trial_belwholesale`) installs `belwholesale_Pages`, `belwholesale_Navi`, `belwholesale_HelpBBF`, `belwholesale_Cash`, `belwholesale_FAM`, `belwholesale_HR`, `belwholesale_Loan`, `belwholesale_Letters`, `belwholesale_TaxReconcile`, and `belwholesale_Sample`.
2. `AppDef.dat` defines `<Flavor ID="FLAVOR_WHOLESALE">` with four sample profiles: `sample_manufacturing business.QBW`, `sample_wholesale-distribution business.QBW`, `sample_product-based business.qbw`, and `sample_service-based business.qbw`.

## Chart of Accounts and Units of Measure

From `Data\StarterFiles.dat` and `coa.dat`:

- **`WholesaleDistributionandSales` starter accounts** add wholesale-specific accounts on top of `basemain`:
  - `16300` `Tractors and Trailers` (FixedAsset)
  - `16500` `Warehouse Equipment` (FixedAsset)
  - `24700` `Customer Deposits` (OtherCurrentLiability)
  - `47900` `Sales` (Income), `48300` `Sales Discounts` (Income), `48900` `Shipping and Delivery Income` (Income)
  - `50300` `Commissions Paid` (CostofGoodsSold), `51200` `Freight Costs` (CostofGoodsSold), `51800` `Merchant Account Fees` (CostofGoodsSold)
- **`Manufacturing` starter accounts** add production inventory buckets:
  - `12900` `Raw Materials Inventory` (OtherCurrentAsset)
  - `13200` `Work in Progress` (OtherCurrentAsset)
  - `13300` `Finished Goods Inventory` (OtherCurrentAsset)
- **`coa.dat`** adds `Manufacturing:Wages - Assembly`, `Inventory Overages/Shortages`, and `Wholesale/Distribution` account groups.
- **`Data\UOMConversions.dat`** defines 6 unit-of-measure families (`Count` base `each`, `Weight` base `pound`, `Length` base `foot`, `Volume` base `gallon`, `Area` base `square foot`, `Time` base `hour`) for case/pack/pound selling vs purchasing conversions.

## Navigator Workflows and Form Templates

`Components\Navigator\wholesale.htm` and `wholesalePage.qpg` lay out the core M&W operational loops:

- **Order-to-cash**: `Estimates / Quotes` -> `Sales Orders` (with fulfillment and backorder tracking) -> `Invoices` -> `Receive Payments` -> `Deposits`.
- **Procure-to-pay**: `Purchase Orders` -> `Receive Items` (Item Receipt without bill) -> `Receive Bill` (against Item Receipt) or `Receive Items with Bill` -> `Pay Bills`.
- **Custom DES templates shipped**:
  - `WholesaleQuote.DES` (Estimate/Quote with Customer Price Level, Resale No., Credit Limit, Ship Via, Rep/Project)
  - `WholesaleSalesOrderWithRep.DES` (Sales Order with Sales Rep, Backorder/Ordered/Invoiced columns, Ship Date, Price Level)
  - `WholesaleWorkOrder.DES` (Work Order with `W.O. No.`, Due Date, Ordered/Rate/Amount, Ship To)

## Inventory, BOM/Assemblies, and Advanced Warehouse

From `DatabaseManager.DLL`, `DMInventory.DLL`, `DMAdvInvMov.dll`, `QBAdvWarehouseManager.dll`, and `Data\Reports.dat`:

- **Bills of Materials (BOM) and Assemblies**: `abmc_item_assembly_header`, `abmc_item_assembly_lineitem`, `abmc_item_assembly_level_graph`, `abmc_item_assembly_level_graph_pre` (cycle-safe multi-level assembly graph). Building an assembly deducts component items and adds finished goods.
- **Multi-site, Bin, Lot, Serial, and FIFO/Expiration**: `abmc_item_site` and `QBAdvWarehouseManager.dll` (`QBAdvInventoryManager`) back multi-warehouse quantities, bin locations, lot numbers, serial numbers, expiration dates, and FIFO cost lots.
- **M&W and Inventory Reports (`Reports.dat`, 233 total reports)** include:
  - `STDREP_INV_SALESORDERS_BY_CUST` (Open Sales Orders by Customer) and `STDREP_INV_SALESORDERS_BY_ITEM`
  - `STDREP_MWD_PURCHASEORDER_BYITEM` (Open Purchase Orders by Item) and `STDREP_INV_OPENPOBYJOB`
  - `STDREP_PENDING_BUILDSBYSITE` (Pending Builds By Site)
  - `STDREP_MWD_INVENTORYREORDER_BYVENDOR` (Inventory Reorder by Vendor)
  - `STDREP_INV_SHORTAGEBYITEM`, `STDREP_INV_SHORTAGEBYVEND`, `STDREP_INV_SHORTAGEBYSITE`
  - `STDREP_RETAIL_GROSSMARGIN_BY_ITEM` and `STDREP_TEJ_MWD_PROFITABILITY_PRODUCT`
  - `STDREP_MWD_SALES_BY_LOCATION`, `STDREP_MWD_SALES_VOLUME_BY_CUSTOMER`, `STDREP_MWD_SALES_BY_PRODUCT`, `STDREP_MWD_SALES_BY_CUSTOMERTYPE`, `STDREP_MWD_SALES_BYCLASSANDITEMTYPE`
  - `STDREP_INV_STOCKBYSITE`, `STDREP_INV_VALSMRYBYSITE`, `STDREP_INV_QOHBYSITE`, `STDREP_LIST_SITE_DETAIL`
  - `STDREP_INV_TXNBYLOT`, `STDREP_INV_QTYBYLOT`, `STDREP_INV_QTYBYLOTBYSITE`, `STDREP_INV_STOCKBYEXPDATE`, `STDREP_INV_STOCKBYLOTNUMBER`
  - `STDREP_INV_TXNBYSERIAL`, `STDREP_INV_QTYBYSERIAL`, `STDREP_INV_QTYBYSERIALBYSITE`, `STDREP_INV_QTYBYSERIALBYRSB` (Items by Bin Location)
  - `STDREP_INV_FIFO`, `STDREP_FIFO_INV_AGING_SUMMARY`, `STDREP_FIFO_INV_AGING_DETAIL`, `STDREP_INV_TURNOVERBYITEM`

## Mapping to Reference Wholesale Entity Schema (`piparr`)

Typical high-volume wholesale deployments (~500 invoices per trading day, 1,700+ customers, tens of thousands of historical invoices) sync 20 QBXML entities:

- **Lists (9)**: `Account`, `Customer`, `Vendor`, `Employee`, `Item` (all 10 subtypes including `ItemInventory`, `ItemInventoryAssembly`, `ItemNonInventory`, `ItemService`, `ItemOtherCharge`, `ItemDiscount`, `ItemGroup`, `ItemSubtotal`, `ItemSalesTax`, `ItemPayment`), `Terms`, `PriceLevel`, `SalesTaxCode`, `Class`.
- **Transactions (11)**: `Invoice`, `CreditMemo`, `SalesReceipt`, `ReceivePayment`, `Bill`, `BillPaymentCheck`, `PurchaseOrder`, `JournalEntry`, `InventoryAdjustment`, `Check`, `Deposit`.

Two additions in FOSSBooks for full M&W parity beyond those 20 entities:
1. **`SalesOrder` and `Estimate` (Quotes)** + `ItemReceipt` and `BuildAssembly` transactions.
2. **Lot/Expiration/Multi-Site/UOM/Price-Rule tables** for foodservice distribution (weight/case UOM conversions, per-customer `PriceLevel` rules, lot/expiration tracking).
