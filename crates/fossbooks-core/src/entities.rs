use crate::money::Money;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccountType {
    Bank,
    AccountsReceivable,
    OtherCurrentAsset,
    FixedAsset,
    OtherAsset,
    AccountsPayable,
    CreditCard,
    OtherCurrentLiability,
    LongTermLiability,
    Equity,
    Income,
    CostOfGoodsSold,
    Expense,
    OtherIncome,
    OtherExpense,
}

impl AccountType {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bank => "Bank",
            Self::AccountsReceivable => "Accounts Receivable",
            Self::OtherCurrentAsset => "Other Current Asset",
            Self::FixedAsset => "Fixed Asset",
            Self::OtherAsset => "Other Asset",
            Self::AccountsPayable => "Accounts Payable",
            Self::CreditCard => "Credit Card",
            Self::OtherCurrentLiability => "Other Current Liability",
            Self::LongTermLiability => "Long Term Liability",
            Self::Equity => "Equity",
            Self::Income => "Income",
            Self::CostOfGoodsSold => "Cost of Goods Sold",
            Self::Expense => "Expense",
            Self::OtherIncome => "Other Income",
            Self::OtherExpense => "Other Expense",
        }
    }

    /// True when a debit increases the normal balance (assets, COGS, expenses).
    pub fn is_debit_normal(self) -> bool {
        matches!(
            self,
            Self::Bank
                | Self::AccountsReceivable
                | Self::OtherCurrentAsset
                | Self::FixedAsset
                | Self::OtherAsset
                | Self::CostOfGoodsSold
                | Self::Expense
                | Self::OtherExpense
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub list_id: String,
    pub edit_sequence: u64,
    pub account_number: String,
    pub name: String,
    pub full_name: String,
    pub account_type: AccountType,
    pub description: String,
    pub balance: Money,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Address {
    pub addr1: String,
    pub addr2: String,
    pub city: String,
    pub state: String,
    pub postal_code: String,
    pub country: String,
}

impl Default for Address {
    fn default() -> Self {
        Self {
            addr1: String::new(),
            addr2: String::new(),
            city: String::new(),
            state: String::new(),
            postal_code: String::new(),
            country: "USA".to_string(),
        }
    }
}

impl Address {
    pub fn to_multiline(&self) -> String {
        let mut lines = Vec::new();
        if !self.addr1.is_empty() {
            lines.push(self.addr1.clone());
        }
        if !self.addr2.is_empty() {
            lines.push(self.addr2.clone());
        }
        let csz = format!("{}, {} {}", self.city, self.state, self.postal_code)
            .trim()
            .trim_start_matches(',')
            .trim()
            .to_string();
        if !csz.is_empty() {
            lines.push(csz);
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Customer {
    pub list_id: String,
    pub edit_sequence: u64,
    pub name: String,
    pub full_name: String,
    pub company_name: String,
    pub phone: String,
    pub alt_phone: String,
    pub email: String,
    pub contact: String,
    pub bill_address: Address,
    pub ship_address: Address,
    pub terms_id: Option<String>,
    pub terms_name: String,
    pub price_level_id: Option<String>,
    pub price_level_name: String,
    pub sales_rep: String,
    pub resale_number: String,
    pub credit_limit: Money,
    pub balance: Money,
    pub customer_type: String,
    pub is_active: bool,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vendor {
    pub list_id: String,
    pub edit_sequence: u64,
    pub name: String,
    pub company_name: String,
    pub phone: String,
    pub email: String,
    pub contact: String,
    pub address: Address,
    pub terms_name: String,
    pub account_number: String,
    pub balance: Money,
    pub is_1099: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Employee {
    pub list_id: String,
    pub edit_sequence: u64,
    pub name: String,
    pub initials: String,
    pub phone: String,
    pub email: String,
    pub is_sales_rep: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ItemKind {
    Inventory,
    InventoryAssembly,
    NonInventory,
    Service,
    OtherCharge,
    Discount,
    Group,
    Subtotal,
    SalesTax,
    Payment,
}

impl ItemKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Inventory => "Inventory Part",
            Self::InventoryAssembly => "Inventory Assembly",
            Self::NonInventory => "Non-inventory Part",
            Self::Service => "Service",
            Self::OtherCharge => "Other Charge",
            Self::Discount => "Discount",
            Self::Group => "Group",
            Self::Subtotal => "Subtotal",
            Self::SalesTax => "Sales Tax Item",
            Self::Payment => "Payment",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BomComponent {
    pub item_id: String,
    pub item_name: String,
    pub qty_millis: i64,
    pub uom: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    pub list_id: String,
    pub edit_sequence: u64,
    pub name: String,
    pub full_name: String,
    pub sku: String,
    pub kind: ItemKind,
    pub sales_desc: String,
    pub purchase_desc: String,
    pub sales_price: Money,
    pub purchase_cost: Money,
    pub uom: String,
    pub income_account_id: String,
    pub cogs_account_id: String,
    pub asset_account_id: String,
    pub preferred_vendor_id: Option<String>,
    pub qty_on_hand_millis: i64,
    pub qty_on_sales_order_millis: i64,
    pub qty_on_po_millis: i64,
    pub reorder_point_millis: i64,
    pub site_quantities_millis: BTreeMap<String, i64>,
    pub bom: Vec<BomComponent>,
    pub lot_tracking: bool,
    pub is_taxable: bool,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Terms {
    pub list_id: String,
    pub name: String,
    pub net_days: u16,
    pub discount_pct_bps: u16,
    pub discount_days: u16,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PriceLevel {
    pub list_id: String,
    pub name: String,
    /// Percentage adjustment in basis points (-500 = -5.00%, +1000 = +10.00%).
    pub fixed_pct_bps: i32,
    pub per_item_prices: BTreeMap<String, Money>,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesTaxCode {
    pub list_id: String,
    pub name: String,
    pub description: String,
    pub is_taxable: bool,
    pub rate_bps: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Class {
    pub list_id: String,
    pub name: String,
    pub full_name: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventorySite {
    pub list_id: String,
    pub name: String,
    pub description: String,
    pub is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TxnKind {
    Invoice,
    SalesOrder,
    Estimate,
    CreditMemo,
    SalesReceipt,
    ReceivePayment,
    PurchaseOrder,
    ItemReceipt,
    Bill,
    BillPayment,
    BuildAssembly,
    InventoryAdjustment,
    Check,
    Deposit,
    JournalEntry,
}

impl TxnKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Invoice => "Invoice",
            Self::SalesOrder => "Sales Order",
            Self::Estimate => "Estimate",
            Self::CreditMemo => "Credit Memo",
            Self::SalesReceipt => "Sales Receipt",
            Self::ReceivePayment => "Payment",
            Self::PurchaseOrder => "Purchase Order",
            Self::ItemReceipt => "Item Receipt",
            Self::Bill => "Bill",
            Self::BillPayment => "Bill Payment",
            Self::BuildAssembly => "Build Assembly",
            Self::InventoryAdjustment => "Inv. Adjust",
            Self::Check => "Check",
            Self::Deposit => "Deposit",
            Self::JournalEntry => "Journal Entry",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxnHeader {
    pub txn_id: String,
    pub edit_sequence: u64,
    pub kind: TxnKind,
    pub ref_number: String,
    pub txn_date: NaiveDate,
    pub due_date: Option<NaiveDate>,
    pub ship_date: Option<NaiveDate>,
    pub entity_id: String,
    pub entity_name: String,
    pub account_id: String,
    pub class_name: String,
    pub po_number: String,
    pub terms_name: String,
    pub sales_rep: String,
    pub ship_via: String,
    pub fob: String,
    pub memo: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub is_closed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineItem {
    pub line_id: String,
    pub item_id: String,
    pub item_name: String,
    pub description: String,
    pub qty_millis: i64,
    pub uom: String,
    pub rate: Money,
    pub amount: Money,
    pub taxable: bool,
    pub lot_number: String,
    pub site_name: String,
    pub invoiced_qty_millis: i64,
    pub class_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invoice {
    pub header: TxnHeader,
    pub bill_address: Address,
    pub ship_address: Address,
    pub template_name: String,
    pub lines: Vec<LineItem>,
    pub subtotal: Money,
    pub tax_rate_bps: u32,
    pub tax_amount: Money,
    pub total: Money,
    pub applied_payments: Money,
    pub balance_remaining: Money,
    pub customer_message: String,
    pub source_sales_order_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SalesOrder {
    pub header: TxnHeader,
    pub bill_address: Address,
    pub ship_address: Address,
    pub lines: Vec<LineItem>,
    pub subtotal: Money,
    pub tax_amount: Money,
    pub total: Money,
    pub is_manually_closed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Estimate {
    pub header: TxnHeader,
    pub bill_address: Address,
    pub lines: Vec<LineItem>,
    pub subtotal: Money,
    pub total: Money,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PaymentApplication {
    pub invoice_txn_id: String,
    pub invoice_ref: String,
    pub amount: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReceivePayment {
    pub header: TxnHeader,
    pub payment_method: String,
    pub deposit_to_account_id: String,
    pub total_amount: Money,
    pub applied: Vec<PaymentApplication>,
    pub unused_credit: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PurchaseOrder {
    pub header: TxnHeader,
    pub vendor_address: Address,
    pub ship_to_address: Address,
    pub lines: Vec<LineItem>,
    pub total: Money,
    pub is_received_full: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ExpenseLine {
    pub account_id: String,
    pub account_name: String,
    pub amount: Money,
    pub memo: String,
    pub class_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bill {
    pub header: TxnHeader,
    pub ap_account_id: String,
    #[serde(default)]
    pub expense_lines: Vec<ExpenseLine>,
    pub lines: Vec<LineItem>,
    pub total: Money,
    pub amount_paid: Money,
    pub balance_remaining: Money,
    pub source_po_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillPaymentLine {
    pub bill_txn_id: String,
    pub bill_ref: String,
    pub vendor_name: String,
    pub amount: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BillPayment {
    pub header: TxnHeader,
    pub pay_from_account_id: String,
    pub payment_method: String,
    pub total_amount: Money,
    pub applied: Vec<BillPaymentLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckTxn {
    pub header: TxnHeader,
    pub bank_account_id: String,
    pub payee_name: String,
    pub expense_lines: Vec<ExpenseLine>,
    pub item_lines: Vec<LineItem>,
    pub total: Money,
    pub to_be_printed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DepositLine {
    pub received_from: String,
    pub from_account_id: String,
    pub from_account_name: String,
    pub memo: String,
    pub payment_method: String,
    pub check_ref: String,
    pub amount: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DepositTxn {
    pub header: TxnHeader,
    pub deposit_to_account_id: String,
    pub lines: Vec<DepositLine>,
    pub total: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryAdjustment {
    pub header: TxnHeader,
    pub adjustment_account_id: String,
    pub site_name: String,
    pub item_id: String,
    pub item_name: String,
    pub qty_diff_millis: i64,
    pub unit_cost: Money,
    pub value_change: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterEntry {
    pub txn_id: String,
    pub txn_date: NaiveDate,
    pub txn_kind: TxnKind,
    pub ref_number: String,
    pub payee: String,
    pub memo: String,
    pub debit: Money,
    pub credit: Money,
    pub running_balance: Money,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalLine {
    pub account_id: String,
    pub account_name: String,
    pub debit: Money,
    pub credit: Money,
    pub memo: String,
    pub entity_name: String,
    pub class_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub header: TxnHeader,
    pub lines: Vec<JournalLine>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildAssembly {
    pub header: TxnHeader,
    pub assembly_item_id: String,
    pub assembly_item_name: String,
    pub qty_to_build_millis: i64,
    pub site_name: String,
    pub mark_pending: bool,
}

/// Compact summary row matching QuickBooks Customer Center / Transaction List columns.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TxnSummary {
    pub txn_id: String,
    pub kind: TxnKind,
    pub ref_number: String,
    pub txn_date: NaiveDate,
    pub entity_id: String,
    pub entity_name: String,
    pub account_name: String,
    pub amount: Money,
    pub open_balance: Money,
    pub memo: String,
    pub sales_rep: String,
    pub terms_name: String,
    pub due_date: Option<NaiveDate>,
}
