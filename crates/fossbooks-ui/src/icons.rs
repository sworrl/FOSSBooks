use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions};
use std::cell::RefCell;
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QbIcon {
    // Sidebar / Toolbar / Ribbon
    Home,
    Insights,
    Customers,
    Vendors,
    Employees,
    Items,
    SalesOrders,
    Invoice,
    PurchaseOrders,
    ChartOfAccounts,
    Reports,
    ServerAudit,
    Search,
    ChevronPrev,
    ChevronNext,
    NewDoc,
    Save,
    Print,
    Email,
    Copy,
    Delete,
    Checkmark,
    Dollar,
    Calendar,
    Bank,
    // SuperNav Home Page specific workflow icons
    ReceiveInventory,
    BillsAgainstInv,
    EnterBills,
    PayBills,
    SalesTax,
    Estimates,
    SalesReceipt,
    ReceivePayments,
    StatementCharges,
    FinanceCharges,
    Statements,
    Refunds,
    PayrollCenter,
    EnterTime,
    PayEmployees,
    PayLiabilities,
    PayrollForms,
    InventoryActivities,
    AdjustQty,
    Warehouse,
    RecordDeposits,
    Reconcile,
    WriteChecks,
    CheckRegister,
    PrintChecks,
    CreditCard,
    // v27.001.002 Collaboration, Directory, Updater, Mail
    TeamChat,
    HandOff,
    Directory,
    Updater,
    EmailSend,
    CloudSync,
}

impl QbIcon {
    fn png_bytes(self) -> (&'static str, &'static [u8]) {
        match self {
            Self::Home => ("home", include_bytes!("../../../assets/icons/home.png")),
            Self::Insights => ("insights", include_bytes!("../../../assets/icons/insights.png")),
            Self::Customers => ("customers", include_bytes!("../../../assets/icons/customers.png")),
            Self::Vendors => ("vendors", include_bytes!("../../../assets/icons/vendors.png")),
            Self::Employees => ("employees", include_bytes!("../../../assets/icons/employees.png")),
            Self::Items => ("items", include_bytes!("../../../assets/icons/items.png")),
            Self::SalesOrders => ("sales_orders", include_bytes!("../../../assets/icons/sales_orders.png")),
            Self::Invoice => ("invoice", include_bytes!("../../../assets/icons/invoice.png")),
            Self::PurchaseOrders => ("purchase_orders", include_bytes!("../../../assets/icons/purchase_orders.png")),
            Self::ChartOfAccounts => ("chart_of_accounts", include_bytes!("../../../assets/icons/chart_of_accounts.png")),
            Self::Reports => ("reports", include_bytes!("../../../assets/icons/reports.png")),
            Self::ServerAudit => ("server_audit", include_bytes!("../../../assets/icons/server_audit.png")),
            Self::Search => ("search", include_bytes!("../../../assets/icons/search.png")),
            Self::ChevronPrev => ("chevron_prev", include_bytes!("../../../assets/icons/chevron_prev.png")),
            Self::ChevronNext => ("chevron_next", include_bytes!("../../../assets/icons/chevron_next.png")),
            Self::NewDoc => ("new_doc", include_bytes!("../../../assets/icons/new_doc.png")),
            Self::Save => ("save", include_bytes!("../../../assets/icons/save.png")),
            Self::Print => ("print", include_bytes!("../../../assets/icons/print.png")),
            Self::Email => ("email", include_bytes!("../../../assets/icons/email.png")),
            Self::Copy => ("copy", include_bytes!("../../../assets/icons/copy.png")),
            Self::Delete => ("delete", include_bytes!("../../../assets/icons/delete.png")),
            Self::Checkmark => ("checkmark", include_bytes!("../../../assets/icons/checkmark.png")),
            Self::Dollar => ("dollar", include_bytes!("../../../assets/icons/dollar.png")),
            Self::Calendar => ("calendar", include_bytes!("../../../assets/icons/calendar.png")),
            Self::Bank => ("bank", include_bytes!("../../../assets/icons/bank.png")),
            Self::ReceiveInventory => ("receive_inventory", include_bytes!("../../../assets/icons/receive_inventory.png")),
            Self::BillsAgainstInv => ("bills_against_inv", include_bytes!("../../../assets/icons/bills_against_inv.png")),
            Self::EnterBills => ("enter_bills", include_bytes!("../../../assets/icons/enter_bills.png")),
            Self::PayBills => ("pay_bills", include_bytes!("../../../assets/icons/pay_bills.png")),
            Self::SalesTax => ("sales_tax", include_bytes!("../../../assets/icons/sales_tax.png")),
            Self::Estimates => ("estimates", include_bytes!("../../../assets/icons/estimates.png")),
            Self::SalesReceipt => ("sales_receipt", include_bytes!("../../../assets/icons/sales_receipt.png")),
            Self::ReceivePayments => ("receive_payments", include_bytes!("../../../assets/icons/receive_payments.png")),
            Self::StatementCharges => ("statement_charges", include_bytes!("../../../assets/icons/statement_charges.png")),
            Self::FinanceCharges => ("finance_charges", include_bytes!("../../../assets/icons/finance_charges.png")),
            Self::Statements => ("statements", include_bytes!("../../../assets/icons/statements.png")),
            Self::Refunds => ("refunds", include_bytes!("../../../assets/icons/refunds.png")),
            Self::PayrollCenter => ("payroll_center", include_bytes!("../../../assets/icons/payroll_center.png")),
            Self::EnterTime => ("enter_time", include_bytes!("../../../assets/icons/enter_time.png")),
            Self::PayEmployees => ("pay_employees", include_bytes!("../../../assets/icons/pay_employees.png")),
            Self::PayLiabilities => ("pay_liabilities", include_bytes!("../../../assets/icons/pay_liabilities.png")),
            Self::PayrollForms => ("payroll_forms", include_bytes!("../../../assets/icons/payroll_forms.png")),
            Self::InventoryActivities => ("inventory_activities", include_bytes!("../../../assets/icons/inventory_activities.png")),
            Self::AdjustQty => ("adjust_qty", include_bytes!("../../../assets/icons/adjust_qty.png")),
            Self::Warehouse => ("warehouse", include_bytes!("../../../assets/icons/warehouse.png")),
            Self::RecordDeposits => ("record_deposits", include_bytes!("../../../assets/icons/record_deposits.png")),
            Self::Reconcile => ("reconcile", include_bytes!("../../../assets/icons/reconcile.png")),
            Self::WriteChecks => ("write_checks", include_bytes!("../../../assets/icons/write_checks.png")),
            Self::CheckRegister => ("check_register", include_bytes!("../../../assets/icons/check_register.png")),
            Self::PrintChecks => ("print_checks", include_bytes!("../../../assets/icons/print_checks.png")),
            Self::CreditCard => ("credit_card", include_bytes!("../../../assets/icons/credit_card.png")),
            Self::TeamChat => ("team_chat", include_bytes!("../../../assets/icons/team_chat.png")),
            Self::HandOff => ("hand_off", include_bytes!("../../../assets/icons/hand_off.png")),
            Self::Directory => ("directory", include_bytes!("../../../assets/icons/directory.png")),
            Self::Updater => ("updater", include_bytes!("../../../assets/icons/updater.png")),
            Self::EmailSend => ("email_send", include_bytes!("../../../assets/icons/email_send.png")),
            Self::CloudSync => ("cloud_sync", include_bytes!("../../../assets/icons/cloud_sync.png")),
        }
    }
}

thread_local! {
    static ICON_TEXTURES: RefCell<HashMap<QbIcon, TextureHandle>> = RefCell::new(HashMap::new());
}

fn get_or_load_texture(ctx: &egui::Context, icon: QbIcon) -> Option<TextureHandle> {
    ICON_TEXTURES.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some(tex) = map.get(&icon) {
            return Some(tex.clone());
        }
        let (name, bytes) = icon.png_bytes();
        let img = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h) = img.dimensions();
        let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
        let tex = ctx.load_texture(format!("qb_icon_{name}"), color_img, TextureOptions::LINEAR);
        map.insert(icon, tex.clone());
        Some(tex)
    })
}

/// Renders a crisp 4x supersampled (64x64) clean-room QuickBooks accounting icon.
pub fn paint_icon(p: &Painter, rect: Rect, icon: QbIcon, _on_dark: bool) {
    if let Some(tex) = get_or_load_texture(p.ctx(), icon) {
        p.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
}
