use crate::entities::{
    Account, AccountType, Bill, Customer, Invoice, Item, ItemKind, PurchaseOrder, SalesOrder,
    Vendor,
};
use crate::money::Money;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReportKind {
    ProfitAndLoss,
    BalanceSheet,
    TrialBalance,
    AccountListing,
    ArAgingSummary,
    OpenInvoices,
    SalesByCustomer,
    CustomerBalanceSummary,
    ApAgingSummary,
    UnpaidBills,
    VendorBalanceSummary,
    OpenPurchaseOrders,
    InventoryValuationSummary,
    InventoryReorderByVendor,
    OpenSalesOrdersByCustomer,
}

impl ReportKind {
    pub fn all() -> &'static [ReportKind] {
        &[
            Self::ProfitAndLoss,
            Self::BalanceSheet,
            Self::TrialBalance,
            Self::AccountListing,
            Self::ArAgingSummary,
            Self::OpenInvoices,
            Self::SalesByCustomer,
            Self::CustomerBalanceSummary,
            Self::ApAgingSummary,
            Self::UnpaidBills,
            Self::VendorBalanceSummary,
            Self::OpenPurchaseOrders,
            Self::InventoryValuationSummary,
            Self::InventoryReorderByVendor,
            Self::OpenSalesOrdersByCustomer,
        ]
    }

    pub fn qb_id(self) -> &'static str {
        match self {
            Self::ProfitAndLoss => "STDREP_PANDL_STD",
            Self::BalanceSheet => "STDREP_BS_STD",
            Self::TrialBalance => "STDREP_TRIALBAL",
            Self::AccountListing => "STDREP_ACCOUNT_LIST",
            Self::ArAgingSummary => "STDREP_ARAGING_SMRY",
            Self::OpenInvoices => "STDREP_OPENINVOICE",
            Self::SalesByCustomer => "STDREP_SALESBYCUSTSMRY",
            Self::CustomerBalanceSummary => "STDREP_CUSTBALSMRY",
            Self::ApAgingSummary => "STDREP_APAGING_SMRY",
            Self::UnpaidBills => "STDREP_OPENBILL",
            Self::VendorBalanceSummary => "STDREP_VENDBALSMRY",
            Self::OpenPurchaseOrders => "STDREP_OPENPO",
            Self::InventoryValuationSummary => "STDREP_INV_VALSMRY",
            Self::InventoryReorderByVendor => "STDREP_MWD_INVENTORYREORDER_BYVENDOR",
            Self::OpenSalesOrdersByCustomer => "STDREP_INV_SALESORDERS_BY_CUST",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::ProfitAndLoss => "Profit & Loss Standard",
            Self::BalanceSheet => "Balance Sheet Standard",
            Self::TrialBalance => "Trial Balance",
            Self::AccountListing => "Account Listing",
            Self::ArAgingSummary => "A/R Aging Summary",
            Self::OpenInvoices => "Open Invoices",
            Self::SalesByCustomer => "Sales by Customer Summary",
            Self::CustomerBalanceSummary => "Customer Balance Summary",
            Self::ApAgingSummary => "A/P Aging Summary",
            Self::UnpaidBills => "Unpaid Bills Detail",
            Self::VendorBalanceSummary => "Vendor Balance Summary",
            Self::OpenPurchaseOrders => "Open Purchase Orders",
            Self::InventoryValuationSummary => "Inventory Valuation Summary",
            Self::InventoryReorderByVendor => "Inventory Reorder by Vendor",
            Self::OpenSalesOrdersByCustomer => "Open Sales Orders by Customer",
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            Self::ProfitAndLoss | Self::BalanceSheet | Self::TrialBalance | Self::AccountListing => {
                "Company & Financial"
            }
            Self::ArAgingSummary
            | Self::OpenInvoices
            | Self::SalesByCustomer
            | Self::CustomerBalanceSummary => "Customers & Receivables",
            Self::ApAgingSummary
            | Self::UnpaidBills
            | Self::VendorBalanceSummary
            | Self::OpenPurchaseOrders => "Vendors & Payables",
            Self::InventoryValuationSummary
            | Self::InventoryReorderByVendor
            | Self::OpenSalesOrdersByCustomer => "Inventory & Wholesale",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportColumn {
    pub title: String,
    pub align_right: bool,
    pub width_weight: f32,
}

impl ReportColumn {
    fn left(title: &str, width_weight: f32) -> Self {
        Self {
            title: title.to_string(),
            align_right: false,
            width_weight,
        }
    }

    fn right(title: &str, width_weight: f32) -> Self {
        Self {
            title: title.to_string(),
            align_right: true,
            width_weight,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportRow {
    pub cells: Vec<String>,
    pub is_section: bool,
    pub is_total: bool,
    pub drill_ref: Option<String>,
}

impl ReportRow {
    fn data(cells: Vec<String>) -> Self {
        Self {
            cells,
            is_section: false,
            is_total: false,
            drill_ref: None,
        }
    }

    fn data_drill(cells: Vec<String>, ref_no: String) -> Self {
        Self {
            cells,
            is_section: false,
            is_total: false,
            drill_ref: Some(ref_no),
        }
    }

    fn section(label: &str, cols: usize) -> Self {
        let mut cells = vec![String::new(); cols.max(1)];
        cells[0] = label.to_string();
        Self {
            cells,
            is_section: true,
            is_total: false,
            drill_ref: None,
        }
    }

    fn total(cells: Vec<String>) -> Self {
        Self {
            cells,
            is_section: false,
            is_total: true,
            drill_ref: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportTable {
    pub kind: ReportKind,
    pub qb_id: String,
    pub title: String,
    pub subtitle: String,
    pub columns: Vec<ReportColumn>,
    pub rows: Vec<ReportRow>,
    pub footer_note: String,
}

impl ReportTable {
    pub fn to_csv(&self) -> String {
        fn esc(s: &str) -> String {
            if s.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.to_string()
            }
        }
        let mut out = String::new();
        out.push_str(&format!("{},{}\n", esc(&self.title), esc(&self.subtitle)));
        let hdr: Vec<String> = self.columns.iter().map(|c| esc(&c.title)).collect();
        out.push_str(&hdr.join(","));
        out.push('\n');
        for row in &self.rows {
            let line: Vec<String> = (0..self.columns.len())
                .map(|i| esc(row.cells.get(i).map(|s| s.as_str()).unwrap_or("")))
                .collect();
            out.push_str(&line.join(","));
            out.push('\n');
        }
        out
    }
}

pub struct ReportInput<'a> {
    pub company_name: &'a str,
    pub as_of: NaiveDate,
    pub accounts: &'a [Account],
    pub customers: &'a [Customer],
    pub vendors: &'a [Vendor],
    pub items: &'a [Item],
    pub invoices: &'a [Invoice],
    pub sales_orders: &'a [SalesOrder],
    pub purchase_orders: &'a [PurchaseOrder],
    pub bills: &'a [Bill],
}

fn acct_label(a: &Account) -> String {
    if a.account_number.is_empty() {
        a.name.clone()
    } else {
        format!("{} - {}", a.account_number, a.name)
    }
}

fn net_income_cents(accounts: &[Account]) -> i64 {
    let mut income: i64 = 0;
    let mut cogs: i64 = 0;
    let mut exp: i64 = 0;
    let mut oth_inc: i64 = 0;
    let mut oth_exp: i64 = 0;
    for a in accounts {
        match a.account_type {
            AccountType::Income => income += a.balance.cents(),
            AccountType::CostOfGoodsSold => cogs += a.balance.cents(),
            AccountType::Expense => exp += a.balance.cents(),
            AccountType::OtherIncome => oth_inc += a.balance.cents(),
            AccountType::OtherExpense => oth_exp += a.balance.cents(),
            _ => {}
        }
    }
    income - cogs - exp + oth_inc - oth_exp
}

fn bucket_days(as_of: NaiveDate, due_opt: Option<NaiveDate>, txn_date: NaiveDate) -> usize {
    let due = due_opt.unwrap_or(txn_date);
    let days = (as_of - due).num_days();
    if days <= 0 {
        0 // Current
    } else if days <= 30 {
        1
    } else if days <= 60 {
        2
    } else if days <= 90 {
        3
    } else {
        4
    }
}

pub fn generate_report(kind: ReportKind, input: &ReportInput<'_>) -> ReportTable {
    let subtitle = format!("{} | As of {}", input.company_name, input.as_of);
    match kind {
        ReportKind::ProfitAndLoss => build_pnl(kind, subtitle, input),
        ReportKind::BalanceSheet => build_balance_sheet(kind, subtitle, input),
        ReportKind::TrialBalance => build_trial_balance(kind, subtitle, input),
        ReportKind::AccountListing => build_account_listing(kind, subtitle, input),
        ReportKind::ArAgingSummary => build_ar_aging(kind, subtitle, input),
        ReportKind::OpenInvoices => build_open_invoices(kind, subtitle, input),
        ReportKind::SalesByCustomer => build_sales_by_customer(kind, subtitle, input),
        ReportKind::CustomerBalanceSummary => build_customer_balance(kind, subtitle, input),
        ReportKind::ApAgingSummary => build_ap_aging(kind, subtitle, input),
        ReportKind::UnpaidBills => build_unpaid_bills(kind, subtitle, input),
        ReportKind::VendorBalanceSummary => build_vendor_balance(kind, subtitle, input),
        ReportKind::OpenPurchaseOrders => build_open_pos(kind, subtitle, input),
        ReportKind::InventoryValuationSummary => build_inv_valuation(kind, subtitle, input),
        ReportKind::InventoryReorderByVendor => build_inv_reorder(kind, subtitle, input),
        ReportKind::OpenSalesOrdersByCustomer => build_open_sos(kind, subtitle, input),
    }
}

fn build_pnl(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![ReportColumn::left("Account", 3.2), ReportColumn::right("Total", 1.2)];
    let mut rows = Vec::new();

    let push_group = |title: &str,
                      ty: AccountType,
                      accounts: &[Account],
                      rows: &mut Vec<ReportRow>|
     -> i64 {
        let mut group: Vec<&Account> = accounts
            .iter()
            .filter(|a| a.account_type == ty && (a.balance.cents() != 0 || a.is_active))
            .collect();
        group.sort_by(|a, b| a.account_number.cmp(&b.account_number).then(a.name.cmp(&b.name)));
        rows.push(ReportRow::section(title, 2));
        let mut sum = 0i64;
        for a in group {
            sum += a.balance.cents();
            rows.push(ReportRow::data(vec![
                format!("  {}", acct_label(a)),
                a.balance.to_string(),
            ]));
        }
        rows.push(ReportRow::total(vec![
            format!("Total {title}"),
            Money(sum).to_string(),
        ]));
        sum
    };

    let inc = push_group("Ordinary Income", AccountType::Income, input.accounts, &mut rows);
    let cogs = push_group("Cost of Goods Sold", AccountType::CostOfGoodsSold, input.accounts, &mut rows);
    let gross_profit = inc - cogs;
    rows.push(ReportRow::total(vec![
        "Gross Profit".into(),
        Money(gross_profit).to_string(),
    ]));
    let exp = push_group("Expense", AccountType::Expense, input.accounts, &mut rows);
    let net_ordinary = gross_profit - exp;
    rows.push(ReportRow::total(vec![
        "Net Ordinary Income".into(),
        Money(net_ordinary).to_string(),
    ]));
    let oth_inc = push_group("Other Income", AccountType::OtherIncome, input.accounts, &mut rows);
    let oth_exp = push_group("Other Expense", AccountType::OtherExpense, input.accounts, &mut rows);
    let net = net_ordinary + oth_inc - oth_exp;
    rows.push(ReportRow::total(vec![
        "Net Income".into(),
        Money(net).to_string(),
    ]));

    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: format!("Accrual basis | {} GL accounts scanned", input.accounts.len()),
    }
}

fn build_balance_sheet(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![ReportColumn::left("Account", 3.2), ReportColumn::right("Balance", 1.2)];
    let mut rows = Vec::new();

    let sum_types = |section: &str, types: &[AccountType], rows: &mut Vec<ReportRow>| -> i64 {
        rows.push(ReportRow::section(section, 2));
        let mut items: Vec<&Account> = input
            .accounts
            .iter()
            .filter(|a| types.contains(&a.account_type) && (a.balance.cents() != 0 || a.is_active))
            .collect();
        items.sort_by(|a, b| a.account_number.cmp(&b.account_number).then(a.name.cmp(&b.name)));
        let mut sum = 0i64;
        for a in items {
            sum += a.balance.cents();
            rows.push(ReportRow::data(vec![
                format!("  {}", acct_label(a)),
                a.balance.to_string(),
            ]));
        }
        rows.push(ReportRow::total(vec![
            format!("Total {section}"),
            Money(sum).to_string(),
        ]));
        sum
    };

    rows.push(ReportRow::section("ASSETS", 2));
    let bank = sum_types("Checking / Savings", &[AccountType::Bank], &mut rows);
    let ar = sum_types("Accounts Receivable", &[AccountType::AccountsReceivable], &mut rows);
    let oca = sum_types("Other Current Assets", &[AccountType::OtherCurrentAsset], &mut rows);
    let fa = sum_types(
        "Fixed & Other Assets",
        &[AccountType::FixedAsset, AccountType::OtherAsset],
        &mut rows,
    );
    let total_assets = bank + ar + oca + fa;
    rows.push(ReportRow::total(vec![
        "TOTAL ASSETS".into(),
        Money(total_assets).to_string(),
    ]));

    rows.push(ReportRow::section("LIABILITIES & EQUITY", 2));
    let ap = sum_types("Accounts Payable", &[AccountType::AccountsPayable], &mut rows);
    let liab_other = sum_types(
        "Credit Cards & Liabilities",
        &[
            AccountType::CreditCard,
            AccountType::OtherCurrentLiability,
            AccountType::LongTermLiability,
        ],
        &mut rows,
    );
    let total_liab = ap + liab_other;
    rows.push(ReportRow::total(vec![
        "Total Liabilities".into(),
        Money(total_liab).to_string(),
    ]));

    rows.push(ReportRow::section("Equity", 2));
    let mut eq_items: Vec<&Account> = input
        .accounts
        .iter()
        .filter(|a| a.account_type == AccountType::Equity)
        .collect();
    eq_items.sort_by(|a, b| a.account_number.cmp(&b.account_number).then(a.name.cmp(&b.name)));
    let mut eq_sum = 0i64;
    for a in eq_items {
        eq_sum += a.balance.cents();
        rows.push(ReportRow::data(vec![
            format!("  {}", acct_label(a)),
            a.balance.to_string(),
        ]));
    }
    let ni = net_income_cents(input.accounts);
    rows.push(ReportRow::data(vec![
        "  Net Income (Current Period)".into(),
        Money(ni).to_string(),
    ]));
    let total_eq = eq_sum + ni;
    rows.push(ReportRow::total(vec![
        "Total Equity".into(),
        Money(total_eq).to_string(),
    ]));
    rows.push(ReportRow::total(vec![
        "TOTAL LIABILITIES & EQUITY".into(),
        Money(total_liab + total_eq).to_string(),
    ]));

    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Balance Sheet generated from Urðarbrunnr/GL balances".into(),
    }
}

fn build_trial_balance(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Account", 2.8),
        ReportColumn::left("Type", 1.3),
        ReportColumn::right("Debit", 1.0),
        ReportColumn::right("Credit", 1.0),
    ];
    let mut accts: Vec<&Account> = input
        .accounts
        .iter()
        .filter(|a| a.balance.cents() != 0 || a.is_active)
        .collect();
    accts.sort_by(|a, b| a.account_number.cmp(&b.account_number).then(a.name.cmp(&b.name)));

    let mut rows = Vec::new();
    let mut tot_dr = 0i64;
    let mut tot_cr = 0i64;
    for a in accts {
        let c = a.balance.cents();
        let (dr, cr) = if a.account_type.is_debit_normal() {
            if c >= 0 { (c, 0) } else { (0, c.saturating_neg()) }
        } else if c >= 0 {
            (0, c)
        } else {
            (c.saturating_neg(), 0)
        };
        tot_dr = tot_dr.saturating_add(dr);
        tot_cr = tot_cr.saturating_add(cr);
        rows.push(ReportRow::data(vec![
            acct_label(a),
            a.account_type.label().into(),
            if dr != 0 { Money(dr).to_string() } else { String::new() },
            if cr != 0 { Money(cr).to_string() } else { String::new() },
        ]));
    }
    rows.push(ReportRow::total(vec![
        "TOTAL".into(),
        if tot_dr == tot_cr {
            "Balanced".into()
        } else {
            format!("Diff {}", Money(tot_dr.saturating_sub(tot_cr)))
        },
        Money(tot_dr).to_string(),
        Money(tot_cr).to_string(),
    ]));

    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: format!("{} accounts listed", input.accounts.len()),
    }
}

fn build_account_listing(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Num", 0.7),
        ReportColumn::left("Account Name", 2.2),
        ReportColumn::left("Type", 1.4),
        ReportColumn::left("Description", 1.8),
        ReportColumn::right("Balance Total", 1.1),
    ];
    let mut accts: Vec<&Account> = input.accounts.iter().collect();
    accts.sort_by(|a, b| a.account_number.cmp(&b.account_number).then(a.name.cmp(&b.name)));
    let rows = accts
        .into_iter()
        .map(|a| {
            ReportRow::data(vec![
                a.account_number.clone(),
                a.name.clone(),
                a.account_type.label().into(),
                a.description.clone(),
                a.balance.to_string(),
            ])
        })
        .collect();
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: format!("Total accounts: {}", input.accounts.len()),
    }
}

fn build_ar_aging(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Customer", 2.2),
        ReportColumn::right("Current", 0.9),
        ReportColumn::right("1 - 30", 0.9),
        ReportColumn::right("31 - 60", 0.9),
        ReportColumn::right("61 - 90", 0.9),
        ReportColumn::right("> 90", 0.9),
        ReportColumn::right("Total Open", 1.0),
    ];
    let mut by_cust: BTreeMap<String, [i64; 5]> = BTreeMap::new();
    for inv in input.invoices {
        if inv.header.txn_date > input.as_of || inv.balance_remaining.cents() == 0 {
            continue;
        }
        let b = bucket_days(input.as_of, inv.header.due_date, inv.header.txn_date);
        let arr = by_cust.entry(inv.header.entity_name.clone()).or_insert([0; 5]);
        arr[b] = arr[b].saturating_add(inv.balance_remaining.cents());
    }
    // Reconcile any customer AR balance (including credits or invoices outside loaded window)
    for c in input.customers {
        if c.balance.cents() == 0 {
            continue;
        }
        let loaded_sum: i64 = by_cust
            .get(&c.name)
            .map(|a| a.iter().copied().fold(0i64, i64::saturating_add))
            .unwrap_or(0);
        let delta = c.balance.cents().saturating_sub(loaded_sum);
        if delta != 0 {
            let arr = by_cust.entry(c.name.clone()).or_insert([0; 5]);
            arr[0] = arr[0].saturating_add(delta);
        }
    }

    let mut rows = Vec::new();
    let mut grand = [0i64; 5];
    for (name, arr) in by_cust {
        let tot: i64 = arr.iter().sum();
        for i in 0..5 {
            grand[i] += arr[i];
        }
        rows.push(ReportRow::data(vec![
            name,
            Money(arr[0]).to_string(),
            Money(arr[1]).to_string(),
            Money(arr[2]).to_string(),
            Money(arr[3]).to_string(),
            Money(arr[4]).to_string(),
            Money(tot).to_string(),
        ]));
    }
    let gtot: i64 = grand.iter().sum();
    rows.push(ReportRow::total(vec![
        "TOTAL".into(),
        Money(grand[0]).to_string(),
        Money(grand[1]).to_string(),
        Money(grand[2]).to_string(),
        Money(grand[3]).to_string(),
        Money(grand[4]).to_string(),
        Money(gtot).to_string(),
    ]));

    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Includes loaded open invoices plus customer AR carry-forward balances".into(),
    }
}

fn build_open_invoices(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Customer", 2.0),
        ReportColumn::left("Date", 0.9),
        ReportColumn::left("Num", 0.9),
        ReportColumn::left("Due Date", 0.9),
        ReportColumn::right("Aging Days", 0.8),
        ReportColumn::right("Open Balance", 1.1),
    ];
    let mut rows = Vec::new();
    let mut sum = 0i64;
    let mut open: Vec<&Invoice> = input
        .invoices
        .iter()
        .filter(|i| i.header.txn_date <= input.as_of && i.balance_remaining.cents() != 0)
        .collect();
    open.sort_by(|a, b| a.header.entity_name.cmp(&b.header.entity_name).then(b.header.txn_date.cmp(&a.header.txn_date)));

    for inv in &open {
        let bal = inv.balance_remaining;
        sum = sum.saturating_add(bal.cents());
        let due = inv.header.due_date.unwrap_or(inv.header.txn_date);
        let aging = (input.as_of - due).num_days().max(0);
        rows.push(ReportRow::data_drill(
            vec![
                inv.header.entity_name.clone(),
                inv.header.txn_date.to_string(),
                inv.header.ref_number.clone(),
                due.to_string(),
                aging.to_string(),
                bal.to_string(),
            ],
            inv.header.ref_number.clone(),
        ));
    }
    rows.push(ReportRow::total(vec![
        format!("Total ({} open invoices)", open.len()),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        Money(sum).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Click any invoice row to open it in Create Invoices".into(),
    }
}

fn build_sales_by_customer(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Customer", 2.6),
        ReportColumn::right("Invoices", 0.7),
        ReportColumn::right("Total Sales", 1.1),
    ];
    let mut map: BTreeMap<String, (usize, i64)> = BTreeMap::new();
    for inv in input.invoices {
        if inv.header.txn_date > input.as_of {
            continue;
        }
        let e = map.entry(inv.header.entity_name.clone()).or_insert((0, 0));
        e.0 += 1;
        let sales_cents = if inv.subtotal.cents() != 0 || inv.tax_amount.cents() != 0 {
            inv.subtotal.cents()
        } else {
            inv.total.cents()
        };
        e.1 = e.1.saturating_add(sales_cents);
    }
    let mut entries: Vec<(String, usize, i64)> = map.into_iter().map(|(k, (n, s))| (k, n, s)).collect();
    entries.sort_by_key(|a| std::cmp::Reverse(a.2));
    let mut rows = Vec::new();
    let mut grand_n = 0usize;
    let mut grand_s = 0i64;
    for (name, n, s) in entries {
        grand_n += n;
        grand_s += s;
        rows.push(ReportRow::data(vec![name, n.to_string(), Money(s).to_string()]));
    }
    rows.push(ReportRow::total(vec![
        "TOTAL".into(),
        grand_n.to_string(),
        Money(grand_s).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Sorted highest to lowest sales across loaded invoices".into(),
    }
}

fn build_customer_balance(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Customer", 2.4),
        ReportColumn::left("Terms", 1.0),
        ReportColumn::left("Rep", 0.6),
        ReportColumn::right("Balance", 1.1),
    ];
    let mut custs: Vec<&Customer> = input
        .customers
        .iter()
        .filter(|c| c.balance.cents() != 0)
        .collect();
    custs.sort_by_key(|a| std::cmp::Reverse(a.balance.cents()));
    let mut sum = 0i64;
    let mut rows = Vec::new();
    for c in &custs {
        sum += c.balance.cents();
        rows.push(ReportRow::data(vec![
            c.name.clone(),
            c.terms_name.clone(),
            c.sales_rep.clone(),
            c.balance.to_string(),
        ]));
    }
    rows.push(ReportRow::total(vec![
        format!("Total ({} customers w/ balance)", custs.len()),
        String::new(),
        String::new(),
        Money(sum).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: format!("Total customers in file: {}", input.customers.len()),
    }
}

fn build_ap_aging(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Vendor", 2.2),
        ReportColumn::right("Current", 0.9),
        ReportColumn::right("1 - 30", 0.9),
        ReportColumn::right("31 - 60", 0.9),
        ReportColumn::right("61 - 90", 0.9),
        ReportColumn::right("> 90", 0.9),
        ReportColumn::right("Total", 1.0),
    ];
    let mut by_vend: BTreeMap<String, [i64; 5]> = BTreeMap::new();
    for b in input.bills {
        if b.header.txn_date > input.as_of || b.balance_remaining.cents() == 0 {
            continue;
        }
        let bucket = bucket_days(input.as_of, b.header.due_date, b.header.txn_date);
        let arr = by_vend.entry(b.header.entity_name.clone()).or_insert([0; 5]);
        arr[bucket] = arr[bucket].saturating_add(b.balance_remaining.cents());
    }
    for v in input.vendors {
        if v.balance.cents() == 0 {
            continue;
        }
        let loaded_sum: i64 = by_vend
            .get(&v.name)
            .map(|a| a.iter().copied().fold(0i64, i64::saturating_add))
            .unwrap_or(0);
        let delta = v.balance.cents().saturating_sub(loaded_sum);
        if delta != 0 {
            let arr = by_vend.entry(v.name.clone()).or_insert([0; 5]);
            arr[0] = arr[0].saturating_add(delta);
        }
    }
    let mut rows = Vec::new();
    let mut grand = [0i64; 5];
    for (name, arr) in by_vend {
        let tot: i64 = arr.iter().sum();
        for i in 0..5 {
            grand[i] += arr[i];
        }
        rows.push(ReportRow::data(vec![
            name,
            Money(arr[0]).to_string(),
            Money(arr[1]).to_string(),
            Money(arr[2]).to_string(),
            Money(arr[3]).to_string(),
            Money(arr[4]).to_string(),
            Money(tot).to_string(),
        ]));
    }
    rows.push(ReportRow::total(vec![
        "TOTAL".into(),
        Money(grand[0]).to_string(),
        Money(grand[1]).to_string(),
        Money(grand[2]).to_string(),
        Money(grand[3]).to_string(),
        Money(grand[4]).to_string(),
        Money(grand.iter().sum()).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Includes unpaid bills and open vendor AP balances".into(),
    }
}

fn build_unpaid_bills(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Vendor", 2.0),
        ReportColumn::left("Date", 0.9),
        ReportColumn::left("Num", 0.9),
        ReportColumn::left("Due Date", 0.9),
        ReportColumn::right("Open Balance", 1.1),
    ];
    let mut open: Vec<&Bill> = input
        .bills
        .iter()
        .filter(|b| b.balance_remaining.cents() > 0)
        .collect();
    open.sort_by(|a, b| a.header.entity_name.cmp(&b.header.entity_name));
    let mut sum = 0i64;
    let mut rows = Vec::new();
    for b in &open {
        sum += b.balance_remaining.cents();
        rows.push(ReportRow::data(vec![
            b.header.entity_name.clone(),
            b.header.txn_date.to_string(),
            b.header.ref_number.clone(),
            b.header.due_date.unwrap_or(b.header.txn_date).to_string(),
            b.balance_remaining.to_string(),
        ]));
    }
    rows.push(ReportRow::total(vec![
        format!("Total ({} unpaid bills)", open.len()),
        String::new(),
        String::new(),
        String::new(),
        Money(sum).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Enter & Pay Bills under Vendors -> Enter Bills / Pay Bills".into(),
    }
}

fn build_vendor_balance(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Vendor", 2.3),
        ReportColumn::left("Terms", 1.0),
        ReportColumn::left("Phone", 1.1),
        ReportColumn::right("Balance", 1.1),
    ];
    let mut vends: Vec<&Vendor> = input
        .vendors
        .iter()
        .filter(|v| v.balance.cents() != 0 || v.is_active)
        .collect();
    vends.sort_by(|a, b| b.balance.cents().cmp(&a.balance.cents()).then(a.name.cmp(&b.name)));
    let mut sum = 0i64;
    let mut rows = Vec::new();
    for v in &vends {
        sum += v.balance.cents();
        rows.push(ReportRow::data(vec![
            v.name.clone(),
            v.terms_name.clone(),
            v.phone.clone(),
            v.balance.to_string(),
        ]));
    }
    rows.push(ReportRow::total(vec![
        format!("Total ({} vendors)", vends.len()),
        String::new(),
        String::new(),
        Money(sum).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Active vendor balances".into(),
    }
}

fn build_open_pos(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Vendor", 2.0),
        ReportColumn::left("Date", 0.9),
        ReportColumn::left("PO #", 0.9),
        ReportColumn::left("Status", 0.9),
        ReportColumn::right("Amount", 1.1),
    ];
    let open: Vec<&PurchaseOrder> = input
        .purchase_orders
        .iter()
        .filter(|p| !p.is_received_full && !p.header.is_closed)
        .collect();
    let mut sum = 0i64;
    let mut rows = Vec::new();
    for p in &open {
        sum += p.total.cents();
        rows.push(ReportRow::data(vec![
            p.header.entity_name.clone(),
            p.header.txn_date.to_string(),
            p.header.ref_number.clone(),
            "Open".into(),
            p.total.to_string(),
        ]));
    }
    rows.push(ReportRow::total(vec![
        format!("Total ({} open POs)", open.len()),
        String::new(),
        String::new(),
        String::new(),
        Money(sum).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Unreceived / open Purchase Orders".into(),
    }
}

fn build_inv_valuation(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Item", 2.0),
        ReportColumn::left("U/M", 0.6),
        ReportColumn::right("On Hand", 0.8),
        ReportColumn::right("Avg Cost", 0.9),
        ReportColumn::right("Asset Value", 1.0),
        ReportColumn::right("Sales Price", 0.9),
        ReportColumn::right("Retail Value", 1.0),
    ];
    let mut rows = Vec::new();
    let mut tot_asset = 0i64;
    let mut tot_retail = 0i64;
    for it in input.items {
        if !it.is_active
            || !matches!(it.kind, ItemKind::Inventory | ItemKind::InventoryAssembly)
        {
            continue;
        }
        if it.qty_on_hand_millis == 0 && it.purchase_cost.cents() == 0 {
            continue;
        }
        let asset_val = it.purchase_cost.mul_qty_millis(it.qty_on_hand_millis).unwrap_or(Money::ZERO);
        let retail_val = it.sales_price.mul_qty_millis(it.qty_on_hand_millis).unwrap_or(Money::ZERO);
        tot_asset = tot_asset.saturating_add(asset_val.cents());
        tot_retail = tot_retail.saturating_add(retail_val.cents());
        rows.push(ReportRow::data(vec![
            it.name.clone(),
            it.uom.clone(),
            format!("{:.2}", it.qty_on_hand_millis as f64 / 1000.0),
            it.purchase_cost.to_string(),
            asset_val.to_string(),
            it.sales_price.to_string(),
            retail_val.to_string(),
        ]));
    }
    let item_rows_count = rows.len();
    rows.push(ReportRow::total(vec![
        format!("TOTAL ({item_rows_count} items)"),
        String::new(),
        String::new(),
        String::new(),
        Money(tot_asset).to_string(),
        String::new(),
        Money(tot_retail).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Valuation = Qty On Hand x Purchase Cost".into(),
    }
}

fn build_inv_reorder(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Item", 2.0),
        ReportColumn::left("U/M", 0.6),
        ReportColumn::right("On Hand", 0.8),
        ReportColumn::right("On SO", 0.8),
        ReportColumn::right("On PO", 0.8),
        ReportColumn::right("Reorder Pt", 0.8),
        ReportColumn::right("Order Qty", 0.9),
    ];
    let mut rows = Vec::new();
    let mut need_count = 0usize;
    for it in input.items {
        if !it.is_active
            || !matches!(it.kind, ItemKind::Inventory | ItemKind::InventoryAssembly)
        {
            continue;
        }
        let avail = it.qty_on_hand_millis - it.qty_on_sales_order_millis + it.qty_on_po_millis;
        if avail <= it.reorder_point_millis && (it.reorder_point_millis > 0 || avail < 0) {
            need_count += 1;
            let suggest = (it.reorder_point_millis - avail).max(1000);
            rows.push(ReportRow::data(vec![
                it.name.clone(),
                it.uom.clone(),
                format!("{:.1}", it.qty_on_hand_millis as f64 / 1000.0),
                format!("{:.1}", it.qty_on_sales_order_millis as f64 / 1000.0),
                format!("{:.1}", it.qty_on_po_millis as f64 / 1000.0),
                format!("{:.1}", it.reorder_point_millis as f64 / 1000.0),
                format!("{:.1}", suggest as f64 / 1000.0),
            ]));
        }
    }
    rows.push(ReportRow::total(vec![
        format!("{need_count} items below reorder threshold"),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Available = On Hand - On Sales Order + On PO".into(),
    }
}

fn build_open_sos(kind: ReportKind, subtitle: String, input: &ReportInput<'_>) -> ReportTable {
    let cols = vec![
        ReportColumn::left("Customer", 2.0),
        ReportColumn::left("Date", 0.9),
        ReportColumn::left("SO #", 0.9),
        ReportColumn::left("PO #", 0.9),
        ReportColumn::right("Open Total", 1.1),
    ];
    let open: Vec<&SalesOrder> = input
        .sales_orders
        .iter()
        .filter(|s| !s.is_manually_closed && !s.header.is_closed)
        .collect();
    let mut sum = 0i64;
    let mut rows = Vec::new();
    for s in &open {
        sum += s.total.cents();
        rows.push(ReportRow::data(vec![
            s.header.entity_name.clone(),
            s.header.txn_date.to_string(),
            s.header.ref_number.clone(),
            s.header.po_number.clone(),
            s.total.to_string(),
        ]));
    }
    rows.push(ReportRow::total(vec![
        format!("Total ({} open sales orders)", open.len()),
        String::new(),
        String::new(),
        String::new(),
        Money(sum).to_string(),
    ]));
    ReportTable {
        kind,
        qb_id: kind.qb_id().into(),
        title: kind.title().into(),
        subtitle,
        columns: cols,
        rows,
        footer_note: "Open Wholesale Sales Orders".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::starter::demo_dataset;

    #[test]
    fn generates_all_reports_and_csv_on_demo_dataset() {
        let ds = demo_dataset();
        let input = ReportInput {
            company_name: &ds.company_name,
            as_of: NaiveDate::from_ymd_opt(2026, 12, 2).unwrap(),
            accounts: &ds.accounts,
            customers: &ds.customers,
            vendors: &ds.vendors,
            items: &ds.items,
            invoices: &ds.invoices,
            sales_orders: &ds.sales_orders,
            purchase_orders: &ds.purchase_orders,
            bills: &[],
        };
        for &kind in ReportKind::all() {
            let tbl = generate_report(kind, &input);
            assert!(!tbl.columns.is_empty());
            assert!(!tbl.rows.is_empty(), "{:?} had no rows", kind);
            let csv = tbl.to_csv();
            assert!(csv.contains(tbl.title.as_str()));
        }
        let tb = generate_report(ReportKind::TrialBalance, &input);
        let last = tb.rows.last().unwrap();
        assert_eq!(last.cells[0], "TOTAL");
        assert_eq!(last.cells[1], "Balanced");

        // Paid-in-full invoice with is_closed == false must NOT appear in Open Invoices
        let mut paid_invs = ds.invoices.clone();
        paid_invs[0].balance_remaining = Money::ZERO;
        paid_invs[0].header.is_closed = false;
        let open_inp = ReportInput {
            invoices: &paid_invs,
            ..input
        };
        let open_tbl = generate_report(ReportKind::OpenInvoices, &open_inp);
        assert!(
            !open_tbl
                .rows
                .iter()
                .any(|r| r.drill_ref.as_deref() == Some(paid_invs[0].header.ref_number.as_str())),
            "paid invoice with is_closed=false must be excluded from Open Invoices"
        );
    }
}
