pub mod banking;
pub mod bills;
pub mod chart_of_accounts;
pub mod company_startup;
pub mod customer_center;
pub mod employee_center;
pub mod form_designer;
pub mod home;
pub mod invoice_form;
pub mod item_list;
pub mod journal_entry;
pub mod onboarding;
pub mod purchase_order_form;
pub mod receive_payments;
pub mod report_center;
pub mod sales_order_form;
pub mod server_audit;
pub mod team_chat;
pub mod vendor_center;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenTab {
    CompanySelect,
    Home,
    CustomerCenter,
    VendorCenter,
    EmployeeCenter,
    CreateInvoice,
    ReceivePayments,
    SalesOrders,
    PurchaseOrders,
    Bills,
    ItemList,
    ChartOfAccounts,
    Banking,
    JournalEntry,
    ReportCenter,
    TeamChat,
    FormDesigner,
    Onboarding,
    ServerAudit,
}

impl OpenTab {
    pub fn title(&self) -> &'static str {
        match self {
            Self::CompanySelect => "No Company Open",
            Self::Home => "Home",
            Self::CustomerCenter => "Customer Center",
            Self::VendorCenter => "Vendor Center",
            Self::EmployeeCenter => "Employee Directory",
            Self::CreateInvoice => "Create Invoices",
            Self::ReceivePayments => "Receive Payments",
            Self::SalesOrders => "Create Sales Orders",
            Self::PurchaseOrders => "Create Purchase Orders",
            Self::Bills => "Enter & Pay Bills",
            Self::ItemList => "Item List",
            Self::ChartOfAccounts => "Chart of Accounts",
            Self::Banking => "Banking & Registers",
            Self::JournalEntry => "Make General Journal Entries",
            Self::ReportCenter => "Report Center",
            Self::TeamChat => "Team Chat & Handoffs",
            Self::FormDesigner => "Forms & Letterhead",
            Self::Onboarding => "Onboarding & URD",
            Self::ServerAudit => "DB Server & Audit",
        }
    }
}
