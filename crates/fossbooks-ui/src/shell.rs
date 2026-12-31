use crate::client::{refresh_all, AppSnapshot, BackendBridge, DisconnectedBridge};
use crate::icons::{paint_icon, QbIcon};
use crate::print_preview::{render_print_preview_modal, NoopPrintHandle, PrintHandle, PrintPreviewState};
use crate::theme::{
    apply_qb_theme_with_palette, load_theme_mode, save_theme_mode, QbPalette, ThemeMode,
};
use crate::updater_ui::{
    NoopUpdaterHandle, ReleaseManifestInfo, UpdaterEvent, UpdaterHandle, UpdaterSettings,
};
use crate::views::banking::{render_banking, BankingAction, BankingState};
use crate::views::bills::{render_bills, BillsState};
use crate::views::chart_of_accounts::{render_chart_of_accounts, ChartOfAccountsState, CoaAction};
use crate::views::company_startup::{
    render_company_startup, CompanyStartupAction, CompanyStartupState, NoopStartupHandle,
    StartupHandle,
};
use crate::views::customer_center::{
    render_customer_center, CustomerAction, CustomerCenterState,
};
use crate::views::employee_center::{
    render_employee_center, EmployeeAction, EmployeeCenterState,
};
use crate::views::form_designer::{
    render_form_designer, FormDesignerAction, FormDesignerState,
};
use crate::views::home::{render_home, HomeState};
use crate::views::invoice_form::{render_invoice_form, InvoiceAction, InvoiceFormState};
use crate::views::item_list::{render_item_list, ItemListAction, ItemListState};
use crate::views::journal_entry::{render_journal_entry, JournalEntryState};
use crate::views::onboarding::{render_onboarding, OnboardingState};
use crate::views::purchase_order_form::{
    render_purchase_orders, PurchaseOrderAction, PurchaseOrderState,
};
use crate::views::receive_payments::{
    render_receive_payments, ReceivePaymentsAction, ReceivePaymentsState,
};
use crate::views::report_center::{render_report_center, ReportAction, ReportCenterState};
use crate::views::sales_order_form::{render_sales_orders, SalesOrderAction, SalesOrderState};
use crate::views::server_audit::{render_server_audit, ServerAuditAction};
use crate::views::team_chat::{render_team_chat, TeamChatAction, TeamChatState};
use crate::views::vendor_center::{render_vendor_center, VendorAction, VendorCenterState};
use crate::views::OpenTab;
use egui::{
    Align2, ColorImage, CornerRadius, FontId, Key, Modifiers, Pos2, Rect, ResizeDirection,
    RichText, Sense, Stroke, TextureHandle, TextureOptions, Vec2,
};
use fossbooks_core::reports::ReportKind;
use fossbooks_core::{AccountType, CompanyFileKind, WriteMode, FOSSBOOKS_VERSION};
use fossbooks_print::{
    build_check_doc_branded, build_customer_statement_doc_branded, build_invoice_doc_branded,
    build_pick_list_doc_branded, build_purchase_order_doc_branded, build_sales_order_doc_branded,
    FormBranding, PrintDoc,
};
use fossbooks_proto::{ClientTransportKind, RpcRequest};

const LOGO_128_PNG: &[u8] = include_bytes!("../../../assets/branding/fossbooks-logo-128.png");

fn load_logo_texture(ctx: &egui::Context) -> Option<TextureHandle> {
    let img = image::load_from_memory(LOGO_128_PNG).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    let color_img = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], img.as_raw());
    Some(ctx.load_texture("fossbooks-logo", color_img, TextureOptions::LINEAR))
}

pub struct FossBooksApp {
    bridge: Box<dyn BackendBridge>,
    updater: Box<dyn UpdaterHandle>,
    printer: Box<dyn PrintHandle>,
    startup: Box<dyn StartupHandle>,
    snap: AppSnapshot,
    fonts_loaded: bool,
    applied_dark: Option<bool>,
    applied_theme_sig: u64,
    theme_mode: ThemeMode,
    logo_tex: Option<TextureHandle>,
    custom_logo_tex: Option<(u64, TextureHandle)>,
    open_tabs: Vec<OpenTab>,
    active_tab: OpenTab,
    find_modal_open: bool,
    about_modal_open: bool,
    updater_modal_open: bool,
    email_modal_open: bool,
    print_preview: PrintPreviewState,
    email_to: String,
    email_subject: String,
    email_body: String,
    updater_settings: UpdaterSettings,
    updater_status: String,
    update_available: Option<ReleaseManifestInfo>,
    update_ready_restart: Option<(String, String)>,
    find_query: String,
    sidebar_search: String,
    show_left_icon_bar: bool,
    left_bar_collapsed: bool,
    show_top_icon_bar: bool,
    sec_shortcuts_open: bool,
    sec_balances_open: bool,
    sec_windows_open: bool,
    home_state: HomeState,
    customer_center: CustomerCenterState,
    vendor_center: VendorCenterState,
    employee_center: EmployeeCenterState,
    invoice_form: InvoiceFormState,
    receive_payments: ReceivePaymentsState,
    sales_order: SalesOrderState,
    purchase_order: PurchaseOrderState,
    bills: BillsState,
    item_list: ItemListState,
    coa: ChartOfAccountsState,
    banking: BankingState,
    journal_entry: JournalEntryState,
    report_center: ReportCenterState,
    team_chat: TeamChatState,
    form_designer: FormDesignerState,
    company_startup: CompanyStartupState,
    onboarding: OnboardingState,
    branding: FormBranding,
    branding_from_disk: bool,
    last_synced_company_name: String,
    require_company_login: bool,
    signed_in_company_user: Option<String>,
}

impl FossBooksApp {
    pub fn new(bridge: Box<dyn BackendBridge>, initial_theme: Option<ThemeMode>) -> Self {
        Self::with_updater(bridge, initial_theme, Box::new(NoopUpdaterHandle::default()))
    }

    pub fn with_updater(
        bridge: Box<dyn BackendBridge>,
        initial_theme: Option<ThemeMode>,
        updater: Box<dyn UpdaterHandle>,
    ) -> Self {
        Self::with_handles(
            bridge,
            initial_theme,
            updater,
            Box::new(NoopPrintHandle),
        )
    }

    pub fn with_handles(
        bridge: Box<dyn BackendBridge>,
        initial_theme: Option<ThemeMode>,
        updater: Box<dyn UpdaterHandle>,
        printer: Box<dyn PrintHandle>,
    ) -> Self {
        Self::with_handles_and_branding(bridge, initial_theme, updater, printer, None)
    }

    pub fn with_handles_and_branding(
        bridge: Box<dyn BackendBridge>,
        initial_theme: Option<ThemeMode>,
        updater: Box<dyn UpdaterHandle>,
        printer: Box<dyn PrintHandle>,
        initial_branding: Option<FormBranding>,
    ) -> Self {
        Self::with_handles_full(
            bridge,
            initial_theme,
            updater,
            printer,
            Box::new(NoopStartupHandle),
            initial_branding,
            false,
        )
    }

    pub fn with_handles_full(
        mut bridge: Box<dyn BackendBridge>,
        initial_theme: Option<ThemeMode>,
        updater: Box<dyn UpdaterHandle>,
        printer: Box<dyn PrintHandle>,
        startup: Box<dyn StartupHandle>,
        initial_branding: Option<FormBranding>,
        start_on_company_select: bool,
    ) -> Self {
        let mut snap = AppSnapshot {
            transport: bridge.transport_kind(),
            ..AppSnapshot::default()
        };
        if start_on_company_select {
            snap.metrics.company_name = "No Company Open".into();
            snap.status_message = "Sign in to a company file to begin.".into();
        } else {
            refresh_all(bridge.as_mut());
            bridge.snapshot(&mut snap);
        }

        let theme_mode = initial_theme.unwrap_or_else(load_theme_mode);
        let updater_settings = updater.current_settings();
        let branding_from_disk = initial_branding.is_some();
        let branding = initial_branding.unwrap_or_else(|| {
            FormBranding::default_for_company(&snap.metrics.company_name)
        });
        let last_synced_company_name = snap.metrics.company_name.clone();
        let company_startup = CompanyStartupState {
            hide_dev_shortcuts: branding_from_disk,
            ..CompanyStartupState::default()
        };
        let active_tab = if start_on_company_select {
            OpenTab::CompanySelect
        } else {
            OpenTab::Home
        };
        let open_tabs = if start_on_company_select {
            vec![OpenTab::CompanySelect]
        } else {
            vec![OpenTab::Home]
        };

        Self {
            bridge,
            updater,
            printer,
            startup,
            snap,
            fonts_loaded: false,
            applied_dark: None,
            applied_theme_sig: 0,
            theme_mode,
            logo_tex: None,
            custom_logo_tex: None,
            open_tabs,
            active_tab,
            find_modal_open: false,
            about_modal_open: false,
            updater_modal_open: false,
            email_modal_open: false,
            print_preview: PrintPreviewState::default(),
            email_to: String::new(),
            email_subject: String::new(),
            email_body: String::new(),
            updater_settings,
            updater_status: "Ready".into(),
            update_available: None,
            update_ready_restart: None,
            find_query: String::new(),
            sidebar_search: String::new(),
            show_left_icon_bar: true,
            left_bar_collapsed: false,
            show_top_icon_bar: false,
            sec_shortcuts_open: true,
            sec_balances_open: true,
            sec_windows_open: true,
            home_state: HomeState::default(),
            customer_center: CustomerCenterState::default(),
            vendor_center: VendorCenterState::default(),
            employee_center: EmployeeCenterState::default(),
            invoice_form: InvoiceFormState::default(),
            receive_payments: ReceivePaymentsState::default(),
            sales_order: SalesOrderState::default(),
            purchase_order: PurchaseOrderState::default(),
            bills: BillsState::default(),
            item_list: ItemListState::default(),
            coa: ChartOfAccountsState::default(),
            banking: BankingState::default(),
            journal_entry: JournalEntryState::default(),
            report_center: ReportCenterState::default(),
            team_chat: TeamChatState::default(),
            form_designer: FormDesignerState::default(),
            company_startup,
            onboarding: OnboardingState::default(),
            branding,
            branding_from_disk,
            last_synced_company_name,
            require_company_login: start_on_company_select,
            signed_in_company_user: None,
        }
    }

    fn is_auth_locked(&self) -> bool {
        self.require_company_login && self.signed_in_company_user.is_none()
    }

    fn reset_all_views(&mut self) {
        self.home_state = HomeState::default();
        self.customer_center = CustomerCenterState::default();
        self.vendor_center = VendorCenterState::default();
        self.employee_center = EmployeeCenterState::default();
        self.invoice_form = InvoiceFormState::default();
        self.receive_payments = ReceivePaymentsState::default();
        self.sales_order = SalesOrderState::default();
        self.purchase_order = PurchaseOrderState::default();
        self.bills = BillsState::default();
        self.item_list = ItemListState::default();
        self.coa = ChartOfAccountsState::default();
        self.banking = BankingState::default();
        self.journal_entry = JournalEntryState::default();
        self.report_center = ReportCenterState::default();
        self.team_chat = TeamChatState::default();
        self.onboarding = OnboardingState::default();
        self.find_modal_open = false;
        self.email_modal_open = false;
        self.print_preview.open = false;
    }

    pub fn branding(&self) -> &FormBranding {
        &self.branding
    }

    pub fn open_tab(&mut self, tab: OpenTab) {
        if self.is_auth_locked()
            && tab != OpenTab::CompanySelect
            && !(tab == OpenTab::Onboarding && !self.branding_from_disk)
        {
            return;
        }
        if !self.open_tabs.contains(&tab) {
            self.open_tabs.push(tab.clone());
        }
        self.active_tab = tab;
    }

    pub fn snapshot(&self) -> &AppSnapshot {
        &self.snap
    }

    pub fn bridge_mut(&mut self) -> &mut dyn BackendBridge {
        self.bridge.as_mut()
    }

    pub fn invoice_form(&self) -> &InvoiceFormState {
        &self.invoice_form
    }

    pub fn invoice_form_mut(&mut self) -> &mut InvoiceFormState {
        &mut self.invoice_form
    }

    pub fn team_chat_state(&self) -> &TeamChatState {
        &self.team_chat
    }

    pub fn updater_available(&self) -> Option<&ReleaseManifestInfo> {
        self.update_available.as_ref()
    }

    pub fn open_print_preview(&mut self, doc: PrintDoc, to_email: String) {
        self.print_preview.open_doc(doc, self.printer.as_ref(), to_email);
    }

    pub fn print_preview_state(&self) -> &PrintPreviewState {
        &self.print_preview
    }

    pub fn close_print_preview(&mut self) {
        self.print_preview.open = false;
    }

    pub fn open_invoice_ref(&mut self, ref_number: String, txn_id: Option<String>) {
        if let Some((idx, inv)) = self
            .snap
            .invoices
            .iter()
            .enumerate()
            .find(|(_, i)| i.header.ref_number.eq_ignore_ascii_case(&ref_number))
        {
            let cloned = inv.clone();
            self.invoice_form.load_existing(&cloned, idx);
        } else {
            self.invoice_form.reset_new(&self.snap);
            self.invoice_form.invoice_no = ref_number.clone();
        }
        self.snap.invoice_loading_ref = Some(ref_number.clone());
        self.bridge.send(RpcRequest::FetchInvoiceDetail {
            ref_number,
            txn_id,
        });
        self.open_tab(OpenTab::CreateInvoice);
    }

    pub fn step_invoice_prev(&mut self) {
        if self.snap.invoices.is_empty() {
            return;
        }
        let next_i = match self.invoice_form.cursor_idx {
            None => 0,
            Some(i) => (i + 1).min(self.snap.invoices.len().saturating_sub(1)),
        };
        let Some(inv) = self.snap.invoices.get(next_i).cloned() else {
            return;
        };
        self.invoice_form.load_existing(&inv, next_i);
        self.snap.invoice_loading_ref = Some(inv.header.ref_number.clone());
        self.bridge.send(RpcRequest::FetchInvoiceDetail {
            ref_number: inv.header.ref_number,
            txn_id: Some(inv.header.txn_id),
        });
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
        save_theme_mode(mode);
        self.applied_dark = None;
    }

    fn close_tab(&mut self, tab: &OpenTab) {
        if *tab == OpenTab::Home || (self.is_auth_locked() && *tab == OpenTab::CompanySelect) {
            return;
        }
        self.open_tabs.retain(|t| t != tab);
        if &self.active_tab == tab {
            let fallback = if self.is_auth_locked() {
                OpenTab::CompanySelect
            } else {
                OpenTab::Home
            };
            self.active_tab = self.open_tabs.last().cloned().unwrap_or(fallback);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) -> bool {
        let mut alt_save = false;
        let auth_locked = self.is_auth_locked();
        ctx.input_mut(|i| {
            if !auth_locked && i.consume_key(Modifiers::CTRL, Key::I) {
                self.open_tab(OpenTab::CreateInvoice);
            } else if !auth_locked && i.consume_key(Modifiers::CTRL, Key::J) {
                self.open_tab(OpenTab::CustomerCenter);
            } else if !auth_locked && i.consume_key(Modifiers::CTRL, Key::A) {
                self.open_tab(OpenTab::ChartOfAccounts);
            } else if !auth_locked && i.consume_key(Modifiers::CTRL, Key::F) {
                self.find_modal_open = !self.find_modal_open;
            } else if i.consume_key(Modifiers::NONE, Key::Escape) {
                if self.print_preview.open {
                    self.print_preview.open = false;
                } else if self.find_modal_open {
                    self.find_modal_open = false;
                } else if self.about_modal_open {
                    self.about_modal_open = false;
                } else if self.updater_modal_open {
                    self.updater_modal_open = false;
                } else if !auth_locked {
                    let cur = self.active_tab.clone();
                    self.close_tab(&cur);
                }
            } else if !auth_locked && i.consume_key(Modifiers::ALT, Key::S) {
                alt_save = true;
            }
        });
        alt_save
    }

    fn mdi_title(&self) -> String {
        if self.active_tab == OpenTab::Home {
            format!("Home - {}", self.snap.metrics.company_name)
        } else {
            self.active_tab.title().to_string()
        }
    }
}

fn tab_icon(tab: &OpenTab) -> QbIcon {
    match tab {
        OpenTab::CompanySelect => QbIcon::NewDoc,
        OpenTab::Home => QbIcon::Home,
        OpenTab::CustomerCenter => QbIcon::Customers,
        OpenTab::VendorCenter => QbIcon::Vendors,
        OpenTab::EmployeeCenter => QbIcon::Employees,
        OpenTab::CreateInvoice => QbIcon::Invoice,
        OpenTab::ReceivePayments => QbIcon::ReceivePayments,
        OpenTab::SalesOrders => QbIcon::SalesOrders,
        OpenTab::PurchaseOrders => QbIcon::PurchaseOrders,
        OpenTab::Bills => QbIcon::EnterBills,
        OpenTab::ItemList => QbIcon::Items,
        OpenTab::ChartOfAccounts => QbIcon::ChartOfAccounts,
        OpenTab::Banking => QbIcon::Bank,
        OpenTab::JournalEntry => QbIcon::ChartOfAccounts,
        OpenTab::ReportCenter => QbIcon::Reports,
        OpenTab::TeamChat => QbIcon::TeamChat,
        OpenTab::FormDesigner => QbIcon::Print,
        OpenTab::Onboarding => QbIcon::NewDoc,
        OpenTab::ServerAudit => QbIcon::ServerAudit,
    }
}

fn handle_window_resize(ctx: &egui::Context) {
    if cfg!(target_arch = "wasm32") {
        return;
    }
    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    if is_max {
        return;
    }
    let screen = ctx.screen_rect();
    let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let m = 5.0_f32;
    let l = pos.x - screen.min.x <= m;
    let r = screen.max.x - pos.x <= m;
    let t = pos.y - screen.min.y <= m;
    let b = screen.max.y - pos.y <= m;
    let dir = match (l, r, t, b) {
        (true, false, true, false) => Some(ResizeDirection::NorthWest),
        (false, true, true, false) => Some(ResizeDirection::NorthEast),
        (true, false, false, true) => Some(ResizeDirection::SouthWest),
        (false, true, false, true) => Some(ResizeDirection::SouthEast),
        (true, false, false, false) => Some(ResizeDirection::West),
        (false, true, false, false) => Some(ResizeDirection::East),
        (false, false, true, false) => Some(ResizeDirection::North),
        (false, false, false, true) => Some(ResizeDirection::South),
        _ => None,
    };
    if let Some(d) = dir {
        let cur = match d {
            ResizeDirection::North | ResizeDirection::South => egui::CursorIcon::ResizeVertical,
            ResizeDirection::East | ResizeDirection::West => egui::CursorIcon::ResizeHorizontal,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => egui::CursorIcon::ResizeNwSe,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => egui::CursorIcon::ResizeNeSw,
        };
        ctx.set_cursor_icon(cur);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
        }
    }
}

fn chrome_win_btn(
    ui: &mut egui::Ui,
    kind: u8,
    is_max: bool,
    pal: &QbPalette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(38.0, 26.0), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let fill = if kind == 2 {
            pal.titlebar_close_hover
        } else {
            pal.titlebar_btn_hover
        };
        ui.painter().rect_filled(rect, CornerRadius::same(4), fill);
    }
    let c = rect.center();
    let stroke = Stroke::new(1.3_f32, pal.titlebar_text);
    match kind {
        0 => {
            ui.painter().line_segment(
                [Pos2::new(c.x - 5.0, c.y + 3.0), Pos2::new(c.x + 5.0, c.y + 3.0)],
                stroke,
            );
        }
        1 => {
            let box_r = Rect::from_center_size(c, Vec2::new(9.5, 9.5));
            ui.painter().rect_stroke(box_r, CornerRadius::same(1), stroke, egui::StrokeKind::Inside);
            if is_max {
                let back_r = Rect::from_center_size(Pos2::new(c.x + 2.0, c.y - 2.0), Vec2::new(8.0, 8.0));
                ui.painter().rect_stroke(back_r, CornerRadius::same(1), Stroke::new(1.0_f32, pal.titlebar_text_muted), egui::StrokeKind::Inside);
            }
        }
        _ => {
            ui.painter().line_segment(
                [Pos2::new(c.x - 4.5, c.y - 4.5), Pos2::new(c.x + 4.5, c.y + 4.5)],
                stroke,
            );
            ui.painter().line_segment(
                [Pos2::new(c.x + 4.5, c.y - 4.5), Pos2::new(c.x - 4.5, c.y + 4.5)],
                stroke,
            );
        }
    }
    resp
}

impl eframe::App for FossBooksApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let want_dark = self.theme_mode.resolve_is_dark(ctx);
        let pal = QbPalette::for_dark_branded(want_dark, &self.branding);
        let theme_sig: u64 = {
            let b = &self.branding;
            let mut h: u64 = if b.apply_ui_theme { 0x9e37_79b9 } else { 1 };
            for byte in b
                .ui_primary_rgb
                .into_iter()
                .chain(b.ui_accent_rgb)
                .chain(b.ui_sidebar_rgb)
            {
                h = h.wrapping_mul(131).wrapping_add(byte as u64);
            }
            h
        };
        if self.applied_dark != Some(want_dark) || self.applied_theme_sig != theme_sig {
            let load_fonts = !self.fonts_loaded;
            apply_qb_theme_with_palette(ctx, want_dark, load_fonts, &pal);
            if load_fonts {
                self.bridge.set_repaint_ctx(ctx.clone());
                self.logo_tex = load_logo_texture(ctx);
                self.fonts_loaded = true;
            }
            self.applied_dark = Some(want_dark);
            self.applied_theme_sig = theme_sig;
        }
        if self.branding.show_logo {
            if let Some(img) = &self.branding.logo_image {
                let needs_reload = self
                    .custom_logo_tex
                    .as_ref()
                    .map(|(k, _)| *k != img.cache_key)
                    .unwrap_or(true);
                if needs_reload {
                    let expected_len = (img.width_px as usize)
                        .saturating_mul(img.height_px as usize)
                        .saturating_mul(4);
                    if img.width_px > 0 && img.height_px > 0 && img.rgba.len() == expected_len {
                        let ci = ColorImage::from_rgba_unmultiplied(
                            [img.width_px as usize, img.height_px as usize],
                            &img.rgba,
                        );
                        let tex = ctx.load_texture(
                            format!("fb-chrome-logo-{}", img.cache_key),
                            ci,
                            TextureOptions::LINEAR,
                        );
                        self.custom_logo_tex = Some((img.cache_key, tex));
                    } else {
                        self.custom_logo_tex = None;
                    }
                }
            } else {
                self.custom_logo_tex = None;
            }
        } else {
            self.custom_logo_tex = None;
        }

        for ev in self.updater.poll() {
            match ev {
                UpdaterEvent::CheckComplete {
                    settings,
                    update_available,
                    status,
                } => {
                    self.updater_settings = *settings;
                    self.update_available = update_available.map(|r| *r);
                    self.updater_status = status;
                }
                UpdaterEvent::InstallFailed(msg) => {
                    self.updater_status = msg;
                }
                UpdaterEvent::ReadyToRestart {
                    version,
                    staged_path,
                    status,
                } => {
                    self.updater_status = status;
                    self.update_ready_restart = Some((version, staged_path));
                }
            }
        }

        self.bridge.snapshot(&mut self.snap);
        if !self.branding_from_disk
            && !self.snap.metrics.company_name.trim().is_empty()
            && self.snap.metrics.company_name != "No Company Open"
            && self.snap.metrics.company_name != self.last_synced_company_name
        {
            self.branding.company_name = self.snap.metrics.company_name.clone();
            self.last_synced_company_name = self.snap.metrics.company_name.clone();
        }
        let auth_locked = self.is_auth_locked();
        if auth_locked
            && self.active_tab != OpenTab::CompanySelect
            && !(self.active_tab == OpenTab::Onboarding && !self.branding_from_disk)
        {
            self.active_tab = OpenTab::CompanySelect;
        }
        if let Some(full_inv) = self.snap.pending_invoice_detail.take() {
            let cur = self.invoice_form.invoice_no.trim().to_string();
            let target = full_inv.header.ref_number.trim();
            if cur.eq_ignore_ascii_case(target)
                || self.snap.invoice_loading_ref.as_deref() == Some(target)
            {
                let idx = self
                    .invoice_form
                    .cursor_idx
                    .or_else(|| {
                        self.snap
                            .invoices
                            .iter()
                            .position(|x| x.header.ref_number.eq_ignore_ascii_case(target))
                    })
                    .unwrap_or(0);
                self.invoice_form.load_existing(&full_inv, idx);
                self.snap.invoice_loading_ref = None;
            }
        }
        let alt_save = self.handle_shortcuts(ctx);
        let is_live_vpn = self.snap.transport == ClientTransportKind::PiparrLiveVpn;
        handle_window_resize(ctx);

        // 0. Bespoke Custom Themed Frameless Top Bar (replaces stock Windows title bar)
        egui::TopBottomPanel::top("fb_custom_titlebar")
            .exact_height(34.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.titlebar_bg)
                    .stroke(Stroke::new(1.0_f32, pal.titlebar_border))
                    .inner_margin(egui::Margin::symmetric(10, 4)),
            )
            .show(ctx, |ui| {
                let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                ui.horizontal(|ui| {
                    if let Some((_, tex)) = &self.custom_logo_tex {
                        ui.image((tex.id(), Vec2::new(18.0, 18.0)));
                    } else if let Some(tex) = &self.logo_tex {
                        ui.image((tex.id(), Vec2::new(18.0, 18.0)));
                    }
                    ui.label(
                        RichText::new(self.branding.effective_app_name())
                            .strong()
                            .size(13.0)
                            .color(pal.titlebar_text),
                    );
                    egui::Frame::NONE
                        .fill(pal.titlebar_btn_hover)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(FOSSBOOKS_VERSION)
                                    .small()
                                    .monospace()
                                    .color(pal.titlebar_text_muted),
                            );
                        });
                    ui.label(
                        RichText::new(&self.snap.metrics.company_name)
                            .size(12.0)
                            .color(pal.titlebar_text_muted),
                    );

                    if !auth_locked {
                        let mode_col = match self.snap.write_mode {
                            WriteMode::ReadOnlyVetting => pal.warn_amber,
                            WriteMode::UrdExclusive => pal.green,
                            WriteMode::UrdPrimaryWithQbOutbox => pal.blue_accent,
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(self.snap.write_mode.label())
                                        .small()
                                        .strong()
                                        .color(pal.on_accent),
                                )
                                .fill(mode_col)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(9)),
                            )
                            .on_hover_text("Click to configure Read-Only / URD-First / QB Outbox mode")
                            .clicked()
                        {
                            self.open_tab(OpenTab::ServerAudit);
                        }
                    }

                    // Draggable spacer before right window controls
                    let controls_reserve = if cfg!(target_arch = "wasm32") { 175.0 } else { 295.0 };
                    let drag_w = (ui.available_width() - controls_reserve).max(40.0);
                    let (_drag_rect, drag_resp) =
                        ui.allocate_exact_size(Vec2::new(drag_w, 26.0), Sense::click_and_drag());
                    if drag_resp.drag_started() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                    }
                    if drag_resp.double_clicked() {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !cfg!(target_arch = "wasm32") {
                            if chrome_win_btn(ui, 2, is_max, &pal).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            if chrome_win_btn(ui, 1, is_max, &pal).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                            }
                            if chrome_win_btn(ui, 0, is_max, &pal).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                            }
                            ui.add_space(6.0);
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(format!("Theme: {}", self.theme_mode.label()))
                                        .small()
                                        .color(pal.titlebar_text),
                                )
                                .fill(pal.titlebar_btn_hover)
                                .stroke(Stroke::NONE)
                                .corner_radius(CornerRadius::same(6)),
                            )
                            .on_hover_text("Cycle theme: Light -> Dark -> System -> Auto (Day/Night)")
                            .clicked()
                        {
                            let next = self.theme_mode.next();
                            self.set_theme_mode(next);
                        }
                        if let Some(rel) = &self.update_available {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(format!("Update {}", rel.version))
                                            .small()
                                            .strong()
                                            .color(pal.on_accent),
                                    )
                                    .fill(pal.green)
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                self.updater_modal_open = true;
                            }
                        }
                    });
                });
            });

        // 1. Top Menu Bar (15-item Enterprise M&W)
        egui::TopBottomPanel::top("qb_menu_bar")
            .frame(
                egui::Frame::NONE
                    .fill(pal.menu_bar)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                egui::menu::bar(ui, |ui| {
                    if auth_locked {
                        ui.menu_button("File", |ui| {
                            if ui.button("Open or Restore Company...").clicked() {
                                self.active_tab = OpenTab::CompanySelect;
                                ui.close_menu();
                            }
                            if !self.branding_from_disk
                                && ui.button("Create New Company (Onboarding)...").clicked()
                            {
                                self.open_tab(OpenTab::Onboarding);
                                ui.close_menu();
                            }
                        });
                        ui.menu_button("View", |ui| {
                            ui.menu_button("Theme", |ui| {
                                for m in [
                                    ThemeMode::Light,
                                    ThemeMode::Dark,
                                    ThemeMode::System,
                                    ThemeMode::AutoDayNight,
                                ] {
                                    if ui.selectable_label(self.theme_mode == m, m.label()).clicked() {
                                        self.set_theme_mode(m);
                                        ui.close_menu();
                                    }
                                }
                            });
                        });
                        ui.menu_button("Help", |ui| {
                            if ui.button("Open Gantry\u{2122} Launcher (Tray Updater)...").clicked() {
                                match self.updater.open_tray_launcher() {
                                    Ok(msg) => self.snap.status_message = msg,
                                    Err(e) => self.snap.status_message = format!("Launcher: {e}"),
                                }
                                ui.close_menu();
                            }
                            if ui.button("Check for Updates...").clicked() {
                                self.updater_modal_open = true;
                                self.updater.check_now(self.updater_settings.clone());
                                ui.close_menu();
                            }
                            if ui.button(format!("About {}...", self.branding.effective_app_name())).clicked() {
                                self.about_modal_open = true;
                                ui.close_menu();
                            }
                        });
                        return;
                    }
                    ui.menu_button("File", |ui| {
                        if ui.button("Open or Restore Company...").clicked() {
                            self.open_tab(OpenTab::CompanySelect);
                            ui.close_menu();
                        }
                        if ui.button("Close Company / Switch Company...").clicked() {
                            self.bridge = Box::new(DisconnectedBridge);
                            self.snap = AppSnapshot::default();
                            self.snap.metrics.company_name = "No Company Open".into();
                            self.snap.status_message = "Company closed. Sign in to open a company file.".into();
                            self.signed_in_company_user = None;
                            self.require_company_login = true;
                            self.reset_all_views();
                            self.open_tabs = vec![OpenTab::CompanySelect];
                            self.active_tab = OpenTab::CompanySelect;
                            ui.close_menu();
                        }
                        if ui.button("Company Onboarding / New Urðarbrunnr DB...").clicked() {
                            self.open_tab(OpenTab::Onboarding);
                            ui.close_menu();
                        }
                        if ui.button("Form Templates & Letterhead...").clicked() {
                            self.open_tab(OpenTab::FormDesigner);
                            ui.close_menu();
                        }
                        if ui.button("Refresh Company Data").clicked() {
                            refresh_all(self.bridge.as_mut());
                            ui.close_menu();
                        }
                        if ui.button("Back Up Company (Urðarbrunnr Sealed)...").clicked() {
                            self.bridge.send(RpcRequest::TriggerBackup);
                            ui.close_menu();
                        }
                        ui.menu_button("Utilities", |ui| {
                            if ui.button("Verify Data (Full Integrity & CRC)...").clicked() {
                                self.bridge.send(RpcRequest::VerifyData);
                                self.open_tab(OpenTab::ServerAudit);
                                ui.close_menu();
                            }
                            if ui.button("Rebuild Data (Backup + Reindex + Compact)...").clicked() {
                                self.bridge.send(RpcRequest::RebuildData);
                                self.open_tab(OpenTab::ServerAudit);
                                ui.close_menu();
                            }
                            if ui.button("Condense / Restore Backup...").clicked() {
                                self.open_tab(OpenTab::ServerAudit);
                                ui.close_menu();
                            }
                            if ui.button("Manage Company Users & Passwords...").clicked() {
                                self.bridge.send(RpcRequest::ListCompanyUsers);
                                self.open_tab(OpenTab::ServerAudit);
                                ui.close_menu();
                            }
                            if ui.button("Host Multi-User Access (Start DB Server)...").clicked() {
                                let p = self.snap.live_company_file.clone();
                                match self.startup.host_company_on_server(&p, true) {
                                    Ok(msg) => self.snap.status_message = msg,
                                    Err(err) => self.snap.status_message = err,
                                }
                                ui.close_menu();
                            }
                        });
                        ui.separator();
                        if ui.button("Server & Read/Write Vetting Guard...").clicked() {
                            self.open_tab(OpenTab::ServerAudit);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Edit", |ui| {
                        if ui.button("Find... (Ctrl+F)").clicked() {
                            self.find_modal_open = true;
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("View", |ui| {
                        if ui.checkbox(&mut self.show_left_icon_bar, "Left Icon Bar").clicked() {
                            if self.show_left_icon_bar {
                                self.show_top_icon_bar = false;
                            }
                            ui.close_menu();
                        }
                        if ui.checkbox(&mut self.show_top_icon_bar, "Top Icon Bar").clicked() {
                            if self.show_top_icon_bar {
                                self.show_left_icon_bar = false;
                            }
                            ui.close_menu();
                        }
                        if ui.checkbox(&mut self.sec_windows_open, "Open Window List").clicked() {
                            ui.close_menu();
                        }
                        if ui
                            .checkbox(&mut self.home_state.show_balances, "Account Balances on Home")
                            .clicked()
                        {
                            ui.close_menu();
                        }
                        ui.separator();
                        ui.menu_button("Theme", |ui| {
                            for m in [
                                ThemeMode::Light,
                                ThemeMode::Dark,
                                ThemeMode::System,
                                ThemeMode::AutoDayNight,
                            ] {
                                if ui.selectable_label(self.theme_mode == m, m.label()).clicked() {
                                    self.set_theme_mode(m);
                                    ui.close_menu();
                                }
                            }
                        });
                    });
                    ui.menu_button("Lists", |ui| {
                        if ui.button("Chart of Accounts (Ctrl+A)").clicked() {
                            self.open_tab(OpenTab::ChartOfAccounts);
                            ui.close_menu();
                        }
                        if ui.button("Item List").clicked() {
                            self.open_tab(OpenTab::ItemList);
                            ui.close_menu();
                        }
                        if ui.button("Form Templates & Letterhead...").clicked() {
                            self.open_tab(OpenTab::FormDesigner);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Customer:Job List (Ctrl+J)").clicked() {
                            self.open_tab(OpenTab::CustomerCenter);
                            ui.close_menu();
                        }
                        if ui.button("Vendor List").clicked() {
                            self.open_tab(OpenTab::VendorCenter);
                            ui.close_menu();
                        }
                        if ui.button("Employee List").clicked() {
                            self.open_tab(OpenTab::EmployeeCenter);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Favorites", |ui| {
                        if ui.button("Create Invoices (Ctrl+I)").clicked() {
                            self.open_tab(OpenTab::CreateInvoice);
                            ui.close_menu();
                        }
                        if ui.button("Sales Orders").clicked() {
                            self.open_tab(OpenTab::SalesOrders);
                            ui.close_menu();
                        }
                        if ui.button("Purchase Orders").clicked() {
                            self.open_tab(OpenTab::PurchaseOrders);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Accountant", |ui| {
                        if ui.button("Chart of Accounts (Ctrl+A)").clicked() {
                            self.open_tab(OpenTab::ChartOfAccounts);
                            ui.close_menu();
                        }
                        if ui.button("Make General Journal Entries...").clicked() {
                            self.open_tab(OpenTab::JournalEntry);
                            ui.close_menu();
                        }
                        if ui.button("Trial Balance Report").clicked() {
                            self.report_center.selected = ReportKind::TrialBalance;
                            self.open_tab(OpenTab::ReportCenter);
                            ui.close_menu();
                        }
                        if ui.button("Audit Trail (Urðarbrunnr SHA-512)").clicked() {
                            self.open_tab(OpenTab::ServerAudit);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Operations", |ui| {
                        if ui.button("Create Quotes (Estimates)").clicked() {
                            self.open_tab(OpenTab::SalesOrders);
                            ui.close_menu();
                        }
                        if ui.button("Create Sales Orders").clicked() {
                            self.open_tab(OpenTab::SalesOrders);
                            ui.close_menu();
                        }
                        if ui.button("Create Invoices (Ctrl+I)").clicked() {
                            self.open_tab(OpenTab::CreateInvoice);
                            ui.close_menu();
                        }
                        if ui.button("Receive Payments").clicked() {
                            self.open_tab(OpenTab::ReceivePayments);
                            ui.close_menu();
                        }
                        if ui.button("Make Deposits").clicked() {
                            self.banking.active_subtab = 1;
                            self.open_tab(OpenTab::Banking);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Create Purchase Orders").clicked() {
                            self.open_tab(OpenTab::PurchaseOrders);
                            ui.close_menu();
                        }
                        if ui.button("Receive Inventory / Enter Bills").clicked() {
                            self.bills.active_subtab = 0;
                            self.open_tab(OpenTab::Bills);
                            ui.close_menu();
                        }
                        if ui.button("Pay Bills").clicked() {
                            self.bills.active_subtab = 1;
                            self.open_tab(OpenTab::Bills);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Item List").clicked() {
                            self.open_tab(OpenTab::ItemList);
                            ui.close_menu();
                        }
                        if ui.button("Adjust Quantity/Value on Hand...").clicked() {
                            if self.item_list.selected_id.is_none() {
                                self.item_list.selected_id = self.snap.items.first().map(|i| i.list_id.clone());
                            }
                            self.item_list.adjust_modal_open = true;
                            self.open_tab(OpenTab::ItemList);
                            ui.close_menu();
                        }
                        if ui.button("Build Assemblies...").clicked() {
                            self.item_list.build_modal_open = true;
                            self.open_tab(OpenTab::ItemList);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Company", |ui| {
                        if ui.button("Home Page").clicked() {
                            self.home_state.active_subtab = 0;
                            self.open_tab(OpenTab::Home);
                            ui.close_menu();
                        }
                        if ui.button("Company Insights").clicked() {
                            self.home_state.active_subtab = 1;
                            self.open_tab(OpenTab::Home);
                            ui.close_menu();
                        }
                        if ui.button("Team Chat & Work Handoffs").clicked() {
                            self.open_tab(OpenTab::TeamChat);
                            ui.close_menu();
                        }
                        if ui.button("DB Server, Provenance & Audit").clicked() {
                            self.open_tab(OpenTab::ServerAudit);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Customers", |ui| {
                        if ui.button("Customer Center (Ctrl+J)").clicked() {
                            self.open_tab(OpenTab::CustomerCenter);
                            ui.close_menu();
                        }
                        if ui.button("Create Invoices (Ctrl+I)").clicked() {
                            self.open_tab(OpenTab::CreateInvoice);
                            ui.close_menu();
                        }
                        if ui.button("Receive Payments").clicked() {
                            self.open_tab(OpenTab::ReceivePayments);
                            ui.close_menu();
                        }
                        if ui.button("Create Sales Orders").clicked() {
                            self.open_tab(OpenTab::SalesOrders);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Vendors", |ui| {
                        if ui.button("Vendor Center").clicked() {
                            self.open_tab(OpenTab::VendorCenter);
                            ui.close_menu();
                        }
                        if ui.button("Create Purchase Orders").clicked() {
                            self.open_tab(OpenTab::PurchaseOrders);
                            ui.close_menu();
                        }
                        if ui.button("Enter Bills").clicked() {
                            self.bills.active_subtab = 0;
                            self.open_tab(OpenTab::Bills);
                            ui.close_menu();
                        }
                        if ui.button("Pay Bills").clicked() {
                            self.bills.active_subtab = 1;
                            self.open_tab(OpenTab::Bills);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Employees", |ui| {
                        if ui.button("Employee Center").clicked() {
                            self.open_tab(OpenTab::EmployeeCenter);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Banking", |ui| {
                        if ui.button("Write Checks...").clicked() {
                            self.banking.active_subtab = 0;
                            self.open_tab(OpenTab::Banking);
                            ui.close_menu();
                        }
                        if ui.button("Make Deposits...").clicked() {
                            self.banking.active_subtab = 1;
                            self.open_tab(OpenTab::Banking);
                            ui.close_menu();
                        }
                        if ui.button("Account Register...").clicked() {
                            self.banking.active_subtab = 2;
                            self.open_tab(OpenTab::Banking);
                            ui.close_menu();
                        }
                        ui.separator();
                        if ui.button("Chart of Accounts (Ctrl+A)").clicked() {
                            self.open_tab(OpenTab::ChartOfAccounts);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Reports", |ui| {
                        if ui.button("Report Center...").clicked() {
                            self.open_tab(OpenTab::ReportCenter);
                            ui.close_menu();
                        }
                        ui.separator();
                        for (lbl, rk) in [
                            ("Profit & Loss Standard", ReportKind::ProfitAndLoss),
                            ("Balance Sheet Standard", ReportKind::BalanceSheet),
                            ("A/R Aging Summary", ReportKind::ArAgingSummary),
                            ("A/P Aging Summary", ReportKind::ApAgingSummary),
                            ("Inventory Valuation Summary", ReportKind::InventoryValuationSummary),
                            ("Open Sales Orders by Customer", ReportKind::OpenSalesOrdersByCustomer),
                        ] {
                            if ui.button(lbl).clicked() {
                                self.report_center.selected = rk;
                                self.open_tab(OpenTab::ReportCenter);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button("Insights Snapshot").clicked() {
                            self.home_state.active_subtab = 1;
                            self.open_tab(OpenTab::Home);
                            ui.close_menu();
                        }
                        if ui.button("Audit Trail Ledger").clicked() {
                            self.open_tab(OpenTab::ServerAudit);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Window", |ui| {
                        let tabs = self.open_tabs.clone();
                        for t in tabs {
                            if ui.button(t.title()).clicked() {
                                self.open_tab(t);
                                ui.close_menu();
                            }
                        }
                        ui.separator();
                        if ui.button("Close Active Window (Esc)").clicked() {
                            let cur = self.active_tab.clone();
                            self.close_tab(&cur);
                            ui.close_menu();
                        }
                    });
                    ui.menu_button("Help", |ui| {
                        if ui.button("Open Gantry\u{2122} Launcher (Tray Updater)...").clicked() {
                            match self.updater.open_tray_launcher() {
                                Ok(msg) => self.snap.status_message = msg,
                                Err(e) => self.snap.status_message = format!("Launcher: {e}"),
                            }
                            ui.close_menu();
                        }
                        if ui.button("Check for Updates...").clicked() {
                            self.updater_modal_open = true;
                            self.updater.check_now(self.updater_settings.clone());
                            ui.close_menu();
                        }
                        if ui.button(format!("About {}...", self.branding.effective_app_name())).clicked() {
                            self.about_modal_open = true;
                            ui.close_menu();
                        }
                    });
                });
            });

        // 2. Optional Top Icon Bar
        if self.show_top_icon_bar && !auth_locked {
            egui::TopBottomPanel::top("qb_top_icon_bar")
                .frame(
                    egui::Frame::NONE
                        .fill(pal.ribbon_bg)
                        .stroke(Stroke::new(1.0_f32, pal.domain_border))
                        .inner_margin(egui::Margin::symmetric(8, 4)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for (ic, label, tab) in [
                            (QbIcon::Home, "Home", OpenTab::Home),
                            (QbIcon::Customers, "Customers", OpenTab::CustomerCenter),
                            (QbIcon::Vendors, "Vendors", OpenTab::VendorCenter),
                            (QbIcon::Employees, "Employees", OpenTab::EmployeeCenter),
                            (QbIcon::Invoice, "Invoices", OpenTab::CreateInvoice),
                            (QbIcon::ReceivePayments, "Payments", OpenTab::ReceivePayments),
                            (QbIcon::SalesOrders, "Sales Orders", OpenTab::SalesOrders),
                            (QbIcon::PurchaseOrders, "POs", OpenTab::PurchaseOrders),
                            (QbIcon::EnterBills, "Bills", OpenTab::Bills),
                            (QbIcon::Items, "Items", OpenTab::ItemList),
                            (QbIcon::Bank, "Banking", OpenTab::Banking),
                            (QbIcon::Reports, "Reports", OpenTab::ReportCenter),
                            (QbIcon::ChartOfAccounts, "Accounts", OpenTab::ChartOfAccounts),
                            (QbIcon::TeamChat, "Team Chat", OpenTab::TeamChat),
                            (QbIcon::ServerAudit, "DB Server", OpenTab::ServerAudit),
                        ] {
                            let is_cur = self.active_tab == tab;
                            let w = (label.len() as f32 * 6.2 + 20.0).clamp(54.0, 96.0);
                            let (rect, r) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::click());
                            if is_cur || r.hovered() {
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(4),
                                    if is_cur { pal.card_bg } else { pal.hover_halo },
                                );
                                ui.painter().rect_stroke(
                                    rect,
                                    CornerRadius::same(4),
                                    Stroke::new(1.0_f32, if is_cur { pal.green } else { pal.domain_border }),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let ir = Rect::from_center_size(
                                Pos2::new(rect.center().x, rect.min.y + 13.0),
                                Vec2::new(18.0, 18.0),
                            );
                            paint_icon(ui.painter(), ir, ic, pal.is_dark);
                            ui.painter().text(
                                Pos2::new(rect.center().x, rect.min.y + 26.0),
                                Align2::CENTER_TOP,
                                label,
                                FontId::proportional(10.0),
                                pal.text,
                            );
                            if r.clicked() {
                                self.open_tab(tab);
                            }
                        }
                    });
                });
        }

        // 3. Bottom Status Bar with Read-Only Vetting / Version indicator
        egui::TopBottomPanel::bottom("qb_status_bar")
            .frame(
                egui::Frame::NONE
                    .fill(pal.status_bg)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .inner_margin(egui::Margin::symmetric(8, 3)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("v{FOSSBOOKS_VERSION}")).small().strong().color(pal.domain_title));
                    ui.separator();
                    ui.label(RichText::new(&self.snap.metrics.company_name).small().strong());
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Source: {}", self.snap.transport.label()))
                            .small()
                            .color(pal.green_dark),
                    );
                    ui.separator();
                    if !auth_locked && (is_live_vpn || self.snap.write_guard_read_only) {
                        let (guard_lbl, guard_col) = if self.snap.write_guard_read_only {
                            ("READ-ONLY VETTING", pal.warn_amber)
                        } else {
                            ("LIVE WRITES UNLOCKED", pal.danger_red)
                        };
                        if ui
                            .add(egui::Button::new(RichText::new(guard_lbl).small().strong().color(guard_col)).frame(false))
                            .clicked()
                        {
                            self.open_tab(OpenTab::ServerAudit);
                        }
                        ui.separator();
                    }
                    ui.label(RichText::new(format!("Seats: {}", self.snap.sessions.len().max(1))).small());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&self.snap.status_message)
                                    .small()
                                    .color(pal.text_muted),
                            )
                            .truncate(),
                        )
                        .on_hover_text(&self.snap.status_message);
                    });
                });
            });

        // 4. Classic Dark Navy Left Icon Bar + Open Windows + Inline Balances
        if self.show_left_icon_bar && !auth_locked {
            let panel_w = if self.left_bar_collapsed { 48.0 } else { 208.0 };
            egui::SidePanel::left("qb_left_bar")
                .resizable(false)
                .exact_width(panel_w)
                .frame(
                    egui::Frame::NONE
                        .fill(pal.navy_sidebar)
                        .inner_margin(egui::Margin::ZERO),
                )
                .show(ctx, |ui| {
                    egui::Frame::NONE
                        .fill(pal.navy_header)
                        .inner_margin(egui::Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.set_min_width(panel_w - 16.0);
                            ui.horizontal(|ui| {
                                if let Some((_, tex)) = &self.custom_logo_tex {
                                    ui.image((tex.id(), Vec2::new(22.0, 22.0)));
                                } else if let Some(tex) = &self.logo_tex {
                                    ui.image((tex.id(), Vec2::new(22.0, 22.0)));
                                }
                                if !self.left_bar_collapsed {
                                    ui.label(RichText::new(self.branding.effective_app_name()).strong().size(13.0).color(pal.navy_text));
                                    ui.label(RichText::new(FOSSBOOKS_VERSION).small().color(pal.navy_text_muted));
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let chev = if self.left_bar_collapsed { ">" } else { "<" };
                                    if ui
                                        .add(
                                            egui::Button::new(RichText::new(chev).small().color(pal.navy_text))
                                                .fill(pal.navy_hover)
                                                .stroke(Stroke::NONE)
                                                .corner_radius(CornerRadius::same(4))
                                                .min_size(Vec2::new(20.0, 18.0)),
                                        )
                                        .clicked()
                                    {
                                        self.left_bar_collapsed = !self.left_bar_collapsed;
                                    }
                                });
                            });
                        });

                    egui::ScrollArea::vertical().show(ui, |ui| {
                        ui.add_space(6.0);

                        if !self.left_bar_collapsed {
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        let r = ui.add(
                                            egui::TextEdit::singleline(&mut self.sidebar_search)
                                                .hint_text("Search (Ctrl+F)")
                                                .desired_width(162.0),
                                        );
                                        if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                                            self.find_query = self.sidebar_search.clone();
                                            self.find_modal_open = true;
                                        }
                                        let (sr, sr_resp) = ui.allocate_exact_size(Vec2::new(16.0, 16.0), Sense::click());
                                        paint_icon(ui.painter(), sr, QbIcon::Search, true);
                                        if sr_resp.clicked() {
                                            self.find_query = self.sidebar_search.clone();
                                            self.find_modal_open = true;
                                        }
                                    });
                                });
                            ui.add_space(6.0);
                        }

                        if !self.left_bar_collapsed {
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                let lbl = if self.sec_shortcuts_open { "v MY SHORTCUTS" } else { "> MY SHORTCUTS" };
                                if ui
                                    .add(egui::Button::new(RichText::new(lbl).small().strong().color(pal.navy_text_muted)).frame(false))
                                    .clicked()
                                {
                                    self.sec_shortcuts_open = !self.sec_shortcuts_open;
                                }
                            });
                        }

                        if self.left_bar_collapsed || self.sec_shortcuts_open {
                            for (ic, label, tab) in [
                                (QbIcon::Home, "Home", OpenTab::Home),
                                (QbIcon::Customers, "Customers", OpenTab::CustomerCenter),
                                (QbIcon::Vendors, "Vendors", OpenTab::VendorCenter),
                                (QbIcon::Employees, "User Directory", OpenTab::EmployeeCenter),
                                (QbIcon::Items, "Items & Services", OpenTab::ItemList),
                                (QbIcon::SalesOrders, "Sales Orders", OpenTab::SalesOrders),
                                (QbIcon::Invoice, "Create Invoices", OpenTab::CreateInvoice),
                                (QbIcon::ReceivePayments, "Receive Payments", OpenTab::ReceivePayments),
                                (QbIcon::PurchaseOrders, "Purchase Orders", OpenTab::PurchaseOrders),
                                (QbIcon::EnterBills, "Enter & Pay Bills", OpenTab::Bills),
                                (QbIcon::Bank, "Banking & Register", OpenTab::Banking),
                                (QbIcon::ChartOfAccounts, "Chart of Accounts", OpenTab::ChartOfAccounts),
                                (QbIcon::Reports, "Report Center", OpenTab::ReportCenter),
                                (QbIcon::Print, "Forms & Letterhead", OpenTab::FormDesigner),
                                (QbIcon::TeamChat, "Team Chat & Handoff", OpenTab::TeamChat),
                                (QbIcon::NewDoc, "Switch Company / Login", OpenTab::CompanySelect),
                                (QbIcon::NewDoc, "Onboarding & URD", OpenTab::Onboarding),
                                (QbIcon::ServerAudit, "DB Server & Audit", OpenTab::ServerAudit),
                            ] {
                                let is_cur = self.active_tab == tab;
                                let row_h = 26.0;
                                let (rect, resp) = ui.allocate_exact_size(Vec2::new(panel_w, row_h), Sense::click());
                                let hov = resp.hovered();
                                if hov {
                                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if is_cur {
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.navy_hover);
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(rect.min, Vec2::new(3.0, row_h)),
                                        CornerRadius::ZERO,
                                        pal.green,
                                    );
                                } else if hov {
                                    ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.navy_hover_soft);
                                }

                                let ir = Rect::from_min_size(
                                    Pos2::new(rect.min.x + 12.0, rect.center().y - 8.0),
                                    Vec2::new(16.0, 16.0),
                                );
                                paint_icon(ui.painter(), ir, ic, true);

                                if !self.left_bar_collapsed {
                                    ui.painter().text(
                                        Pos2::new(ir.max.x + 9.0, rect.center().y),
                                        Align2::LEFT_CENTER,
                                        label,
                                        FontId::proportional(12.0),
                                        if is_cur { pal.on_accent } else { pal.navy_text },
                                    );
                                }
                                if resp.clicked() {
                                    self.open_tab(tab);
                                }
                            }
                        }

                        if !self.left_bar_collapsed {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                let lbl = if self.sec_windows_open { "v OPEN WINDOWS" } else { "> OPEN WINDOWS" };
                                if ui
                                    .add(egui::Button::new(RichText::new(lbl).small().strong().color(pal.navy_text_muted)).frame(false))
                                    .clicked()
                                {
                                    self.sec_windows_open = !self.sec_windows_open;
                                }
                            });
                            if self.sec_windows_open {
                                let tabs = self.open_tabs.clone();
                                for t in tabs {
                                    let active = self.active_tab == t;
                                    ui.horizontal(|ui| {
                                        let row_w = if t == OpenTab::Home { 192.0 } else { 168.0 };
                                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(row_w, 22.0), Sense::click());
                                        if active {
                                            ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.navy_hover);
                                            ui.painter().rect_filled(
                                                Rect::from_min_size(rect.min, Vec2::new(3.0, 22.0)),
                                                CornerRadius::ZERO,
                                                pal.green,
                                            );
                                        } else if resp.hovered() {
                                            ui.painter().rect_filled(rect, CornerRadius::ZERO, pal.navy_hover_soft);
                                        }
                                        let ir = Rect::from_min_size(
                                            Pos2::new(rect.min.x + 12.0, rect.center().y - 6.5),
                                            Vec2::new(13.0, 13.0),
                                        );
                                        paint_icon(ui.painter(), ir, tab_icon(&t), true);
                                        ui.painter().text(
                                            Pos2::new(ir.max.x + 7.0, rect.center().y),
                                            Align2::LEFT_CENTER,
                                            t.title(),
                                            FontId::proportional(11.5),
                                            pal.navy_text,
                                        );
                                        if resp.clicked() {
                                            self.active_tab = t.clone();
                                        }
                                        if t != OpenTab::Home
                                            && ui
                                                .add(
                                                    egui::Button::new(RichText::new("x").small().color(pal.navy_text_muted))
                                                        .frame(false)
                                                        .min_size(Vec2::new(18.0, 18.0)),
                                                )
                                                .clicked()
                                        {
                                            self.close_tab(&t);
                                        }
                                    });
                                }
                            }

                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.add_space(8.0);
                                let lbl = if self.sec_balances_open { "v VIEW BALANCES" } else { "> VIEW BALANCES" };
                                if ui
                                    .add(egui::Button::new(RichText::new(lbl).small().strong().color(pal.navy_text_muted)).frame(false))
                                    .clicked()
                                {
                                    self.sec_balances_open = !self.sec_balances_open;
                                }
                            });
                            if self.sec_balances_open {
                                egui::Frame::NONE
                                    .inner_margin(egui::Margin::symmetric(12, 2))
                                    .show(ui, |ui| {
                                        for acct in self
                                            .snap
                                            .accounts
                                            .iter()
                                            .filter(|a| {
                                                matches!(
                                                    a.account_type,
                                                    AccountType::Bank
                                                        | AccountType::AccountsReceivable
                                                        | AccountType::AccountsPayable
                                                )
                                            })
                                            .take(5)
                                        {
                                            let row_w = ui.available_width();
                                            ui.allocate_ui(Vec2::new(row_w, 16.0), |ui| {
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    ui.monospace(
                                                        RichText::new(acct.balance.to_string())
                                                            .size(10.5)
                                                            .color(pal.navy_text),
                                                    );
                                                    let rem = (ui.available_width() - 4.0).max(20.0);
                                                    ui.allocate_ui_with_layout(
                                                        Vec2::new(rem, 15.0),
                                                        egui::Layout::left_to_right(egui::Align::Center),
                                                        |ui| {
                                                            ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&acct.name)
                                                                        .size(10.5)
                                                                        .color(pal.navy_text_muted),
                                                                )
                                                                .truncate(),
                                                            )
                                                            .on_hover_text(&acct.name);
                                                        },
                                                    );
                                                });
                                            });
                                        }
                                    });
                            }
                        }
                    });
                });
        }

        // 5. Main Workspace Area with Modern MDI Sub-Window Title Bar + Live Vetting Pill
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.workspace_bg).inner_margin(egui::Margin::ZERO))
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(pal.mdi_bar)
                    .stroke(Stroke::new(1.0_f32, pal.domain_border))
                    .inner_margin(egui::Margin::symmetric(10, 5))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (ir, _) = ui.allocate_exact_size(Vec2::new(15.0, 15.0), Sense::hover());
                            paint_icon(ui.painter(), ir, tab_icon(&self.active_tab), pal.is_dark);
                            ui.label(
                                RichText::new(self.mdi_title())
                                    .strong()
                                    .size(12.5)
                                    .color(pal.mdi_text),
                            );

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if self.active_tab != OpenTab::Home
                                    && !(auth_locked && self.active_tab == OpenTab::CompanySelect)
                                    && ui
                                        .add(
                                            egui::Button::new(RichText::new(" X ").small().strong())
                                                .min_size(Vec2::new(24.0, 18.0)),
                                        )
                                        .clicked()
                                {
                                    let cur = self.active_tab.clone();
                                    self.close_tab(&cur);
                                }
                                if !auth_locked && (is_live_vpn || self.snap.write_guard_read_only) {
                                    let (badge_txt, badge_bg) = if self.snap.write_guard_read_only {
                                        ("READ-ONLY VETTING", pal.warn_amber)
                                    } else {
                                        ("LIVE WRITES UNLOCKED", pal.danger_red)
                                    };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(badge_txt)
                                                    .small()
                                                    .strong()
                                                    .color(pal.on_accent),
                                            )
                                            .fill(badge_bg)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(10)),
                                        )
                                        .on_hover_text("Click to review live Urðarbrunnr/QB guard settings")
                                        .clicked()
                                    {
                                        self.open_tab(OpenTab::ServerAudit);
                                    }
                                }
                            });
                        });
                    });

                if let Some(err_msg) = self.snap.last_error.clone() {
                    egui::Frame::NONE
                        .fill(pal.danger_red)
                        .inner_margin(egui::Margin::symmetric(10, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Error: {err_msg}"))
                                        .small()
                                        .strong()
                                        .color(pal.on_accent),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Dismiss").clicked() {
                                        self.snap.last_error = None;
                                    }
                                });
                            });
                        });
                }

                egui::Frame::NONE
                    .fill(pal.workspace_bg)
                    .inner_margin(egui::Margin::same(8))
                    .show(ui, |ui| {
                        egui::ScrollArea::both().show(ui, |ui| match self.active_tab {
                            OpenTab::CompanySelect => {
                                match render_company_startup(
                                    ctx,
                                    ui,
                                    &mut self.company_startup,
                                    self.startup.as_ref(),
                                    &pal,
                                ) {
                                    CompanyStartupAction::OpenedCompany(res) => {
                                        let bridge_opt = self.startup.open_company_bridge(&res);
                                        if bridge_opt.is_none()
                                            && res.kind != CompanyFileKind::StandaloneDemo
                                        {
                                            self.company_startup.status_msg = format!(
                                                "Could not connect to '{}' ({}). Verify the file path or DB server.",
                                                res.company_name, res.file_path
                                            );
                                            self.company_startup.status_ok = false;
                                        } else {
                                            if let Some(mut new_bridge) = bridge_opt {
                                                new_bridge.set_repaint_ctx(ctx.clone());
                                                self.bridge = new_bridge;
                                            }
                                            self.snap = AppSnapshot::default();
                                            self.snap.transport = self.bridge.transport_kind();
                                            self.reset_all_views();
                                            self.signed_in_company_user = Some(res.signed_in_user.clone());
                                            self.snap.status_message = res.message.clone();
                                            self.snap.live_company_file = res.file_path.clone();
                                            if !res.company_name.trim().is_empty() {
                                                self.snap.metrics.company_name = res.company_name.clone();
                                            }
                                            refresh_all(self.bridge.as_mut());
                                            self.bridge.snapshot(&mut self.snap);
                                            self.open_tabs.retain(|t| *t != OpenTab::CompanySelect);
                                            if res.kind == CompanyFileKind::QuickBooksQbw {
                                                self.onboarding.qb_source_path = res.file_path.clone();
                                                if self.onboarding.company_name.trim().is_empty()
                                                    || self.onboarding.company_name == "My Company LLC"
                                                {
                                                    self.onboarding.company_name = res.company_name.clone();
                                                }
                                            }
                                            self.open_tab(OpenTab::Home);
                                        }
                                    }
                                    CompanyStartupAction::GoCreateCompany => {
                                        self.open_tab(OpenTab::Onboarding);
                                    }
                                    CompanyStartupAction::GoServerAudit => {
                                        self.open_tab(OpenTab::ServerAudit);
                                    }
                                    CompanyStartupAction::None => {}
                                }
                            }
                            OpenTab::Home => {
                                if let Some(next) = render_home(ui, &mut self.home_state, &self.snap, &pal) {
                                    self.open_tab(next);
                                }
                            }
                            OpenTab::CustomerCenter => {
                                match render_customer_center(
                                    ui,
                                    &mut self.customer_center,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    CustomerAction::OpenNewInvoiceFor(c) => {
                                        self.invoice_form.reset_new(&self.snap);
                                        self.invoice_form.load_customer(&c);
                                        self.open_tab(OpenTab::CreateInvoice);
                                    }
                                    CustomerAction::OpenReceivePayments(c) => {
                                        self.receive_payments.prefill_customer(&c, &self.snap);
                                        self.open_tab(OpenTab::ReceivePayments);
                                    }
                                    CustomerAction::OpenExistingInvoice(ref_num) => {
                                        self.open_invoice_ref(ref_num, None);
                                    }
                                    CustomerAction::PrintStatement(c) => {
                                        let doc = build_customer_statement_doc_branded(
                                            &self.branding,
                                            &c,
                                            &self.snap.selected_customer_txns,
                                        );
                                        self.open_print_preview(doc, c.email);
                                    }
                                    CustomerAction::HandOffCustomer(att) => {
                                        self.team_chat.prefilled_attachment = Some(att);
                                        self.open_tab(OpenTab::TeamChat);
                                    }
                                    CustomerAction::OpenTab(t) => self.open_tab(t),
                                    CustomerAction::None => {}
                                }
                            }
                            OpenTab::VendorCenter => {
                                match render_vendor_center(
                                    ui,
                                    &mut self.vendor_center,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    VendorAction::OpenTab(t) => self.open_tab(t),
                                    VendorAction::EnterBillFor(v) => {
                                        self.bills.prefill_vendor(&v);
                                        self.open_tab(OpenTab::Bills);
                                    }
                                    VendorAction::PayBills => {
                                        self.bills.active_subtab = 1;
                                        self.open_tab(OpenTab::Bills);
                                    }
                                    VendorAction::None => {}
                                }
                            }
                            OpenTab::EmployeeCenter => {
                                if let EmployeeAction::OpenChatDm(handle) = render_employee_center(
                                    ui,
                                    &mut self.employee_center,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    self.team_chat.active_channel = format!("dm:{handle}");
                                    self.team_chat.target_user = Some(handle);
                                    self.open_tab(OpenTab::TeamChat);
                                }
                            }
                            OpenTab::CreateInvoice => {
                                match render_invoice_form(
                                    ui,
                                    &mut self.invoice_form,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    alt_save,
                                    &pal,
                                ) {
                                    InvoiceAction::CloseTab => {
                                        self.close_tab(&OpenTab::CreateInvoice);
                                    }
                                    InvoiceAction::OpenFind => {
                                        self.find_modal_open = true;
                                    }
                                    InvoiceAction::OpenReceivePayments => {
                                        self.open_tab(OpenTab::ReceivePayments);
                                    }
                                    InvoiceAction::OpenEmailModal => {
                                        let cust_email = self
                                            .snap
                                            .customers
                                            .iter()
                                            .find(|c| c.name.eq_ignore_ascii_case(&self.invoice_form.customer_name))
                                            .map(|c| c.email.clone())
                                            .unwrap_or_default();
                                        self.email_to = cust_email;
                                        self.email_subject = format!(
                                            "Invoice #{} - {}",
                                            self.invoice_form.invoice_no,
                                            self.snap.metrics.company_name
                                        );
                                        let mut summary_lines = Vec::new();
                                        for l in &self.invoice_form.lines {
                                            if !l.item_name.is_empty() || !l.description.is_empty() {
                                                summary_lines.push(format!(
                                                    "- {} x{} {} ({}) @ ${}",
                                                    l.item_name, l.qty, l.uom, l.description, l.rate
                                                ));
                                            }
                                        }
                                        self.email_body = format!(
                                            "Hello {},\n\nPlease find Invoice #{} (Date: {}, Terms: {}):\n\n{}\n\nThank you,\n{}",
                                            self.invoice_form.customer_name,
                                            self.invoice_form.invoice_no,
                                            self.invoice_form.date_str,
                                            self.invoice_form.terms_name,
                                            summary_lines.join("\n"),
                                            self.snap.metrics.company_name
                                        );
                                        self.email_modal_open = true;
                                    }
                                    InvoiceAction::PrintPreview => {
                                        let inv = self.invoice_form.build_invoice_with_snap(&self.snap);
                                        let cust_email = self
                                            .snap
                                            .customers
                                            .iter()
                                            .find(|c| c.name.eq_ignore_ascii_case(&self.invoice_form.customer_name))
                                            .map(|c| c.email.clone())
                                            .unwrap_or_default();
                                        let doc = build_invoice_doc_branded(&self.branding, &inv);
                                        self.open_print_preview(doc, cust_email);
                                    }
                                    InvoiceAction::HandOff(att) => {
                                        self.team_chat.prefilled_attachment = Some(att);
                                        self.open_tab(OpenTab::TeamChat);
                                    }
                                    InvoiceAction::RequestInvoiceDetail { ref_number, txn_id } => {
                                        self.snap.invoice_loading_ref = Some(ref_number.clone());
                                        self.bridge.send(RpcRequest::FetchInvoiceDetail {
                                            ref_number,
                                            txn_id,
                                        });
                                    }
                                    InvoiceAction::None => {}
                                }
                            }
                            OpenTab::ReceivePayments => {
                                if let ReceivePaymentsAction::CloseTab = render_receive_payments(
                                    ui,
                                    &mut self.receive_payments,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    self.close_tab(&OpenTab::ReceivePayments);
                                }
                            }
                            OpenTab::SalesOrders => {
                                match render_sales_orders(
                                    ui,
                                    &mut self.sales_order,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    SalesOrderAction::ConvertToInvoice(draft) => {
                                        self.invoice_form = draft;
                                        self.open_tab(OpenTab::CreateInvoice);
                                    }
                                    SalesOrderAction::PrintPreview(so) => {
                                        let doc = build_sales_order_doc_branded(&self.branding, &so);
                                        self.open_print_preview(doc, String::new());
                                    }
                                    SalesOrderAction::PrintPickList { so, hide_prices } => {
                                        let doc = build_pick_list_doc_branded(
                                            &self.branding,
                                            &so,
                                            hide_prices,
                                        );
                                        self.open_print_preview(doc, String::new());
                                    }
                                    SalesOrderAction::HandOff(att) => {
                                        self.team_chat.prefilled_attachment = Some(att);
                                        self.open_tab(OpenTab::TeamChat);
                                    }
                                    SalesOrderAction::None => {}
                                }
                            }
                            OpenTab::PurchaseOrders => {
                                match render_purchase_orders(
                                    ui,
                                    &mut self.purchase_order,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    PurchaseOrderAction::PrintPreview(po) => {
                                        let doc = build_purchase_order_doc_branded(&self.branding, &po);
                                        self.open_print_preview(doc, String::new());
                                    }
                                    PurchaseOrderAction::ReceiveToBill(po) => {
                                        self.bills.load_from_po(&po);
                                        self.open_tab(OpenTab::Bills);
                                    }
                                    PurchaseOrderAction::None => {}
                                }
                            }
                            OpenTab::Bills => {
                                render_bills(
                                    ui,
                                    &mut self.bills,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                );
                            }
                            OpenTab::ItemList => {
                                if let ItemListAction::OpenReport(rk) = render_item_list(
                                    ui,
                                    &mut self.item_list,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    self.report_center.selected = rk;
                                    self.open_tab(OpenTab::ReportCenter);
                                }
                            }
                            OpenTab::ChartOfAccounts => {
                                match render_chart_of_accounts(
                                    ui,
                                    &mut self.coa,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    CoaAction::OpenRegister(acct_id) => {
                                        self.banking.open_register(acct_id, self.bridge.as_mut());
                                        self.open_tab(OpenTab::Banking);
                                    }
                                    CoaAction::OpenReport(rk) => {
                                        self.report_center.selected = rk;
                                        self.open_tab(OpenTab::ReportCenter);
                                    }
                                    CoaAction::None => {}
                                }
                            }
                            OpenTab::Banking => {
                                if let BankingAction::PrintCheck(chk) = render_banking(
                                    ui,
                                    &mut self.banking,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    let doc = build_check_doc_branded(&self.branding, &chk);
                                    self.open_print_preview(doc, String::new());
                                }
                            }
                            OpenTab::JournalEntry => {
                                render_journal_entry(
                                    ui,
                                    &mut self.journal_entry,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                );
                            }
                            OpenTab::ReportCenter => {
                                match render_report_center(
                                    ui,
                                    &mut self.report_center,
                                    &self.branding,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    ReportAction::OpenInvoice(ref_no) => {
                                        self.open_invoice_ref(ref_no, None);
                                    }
                                    ReportAction::PrintPreview(doc) => {
                                        self.open_print_preview(doc, String::new());
                                    }
                                    ReportAction::ExportCsv { filename, csv } => {
                                        match self.printer.save_csv_report(&filename, &csv) {
                                            Ok(msg) => self.snap.status_message = msg,
                                            Err(e) => {
                                                ctx.copy_text(csv);
                                                self.snap.status_message = format!("CSV copied to clipboard (save unavailable: {e})");
                                            }
                                        }
                                    }
                                    ReportAction::None => {}
                                }
                            }
                            OpenTab::TeamChat => {
                                match render_team_chat(
                                    ui,
                                    &mut self.team_chat,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                ) {
                                    TeamChatAction::OpenCustomer(cid) => {
                                        self.customer_center.selected_id = Some(cid.clone());
                                        self.bridge.send(RpcRequest::GetCustomerTxns { customer_id: cid });
                                        self.open_tab(OpenTab::CustomerCenter);
                                    }
                                    TeamChatAction::OpenInvoice { ref_number, txn_id } => {
                                        self.open_invoice_ref(ref_number, txn_id);
                                    }
                                    TeamChatAction::OpenSalesOrder(ref_or_id) => {
                                        if let Some(idx) = self.snap.sales_orders.iter().position(|so| {
                                            so.header.ref_number.eq_ignore_ascii_case(&ref_or_id)
                                                || so.header.txn_id == ref_or_id
                                        }) {
                                            self.sales_order.selected_idx = idx;
                                        }
                                        self.open_tab(OpenTab::SalesOrders);
                                    }
                                    TeamChatAction::None => {}
                                }
                            }
                            OpenTab::FormDesigner => {
                                match render_form_designer(
                                    ui,
                                    &mut self.form_designer,
                                    &mut self.branding,
                                    &self.snap,
                                    self.printer.as_ref(),
                                    &pal,
                                ) {
                                    FormDesignerAction::OpenPrintPreview(doc) => {
                                        self.open_print_preview(doc, String::new());
                                    }
                                    FormDesignerAction::SavedBranding => {
                                        self.branding_from_disk = true;
                                    }
                                    FormDesignerAction::None => {}
                                }
                            }
                            OpenTab::Onboarding => {
                                render_onboarding(
                                    ui,
                                    &mut self.onboarding,
                                    &self.snap,
                                    self.bridge.as_mut(),
                                    &pal,
                                );
                            }
                            OpenTab::ServerAudit => {
                                match render_server_audit(ui, &self.snap, self.bridge.as_mut(), &pal) {
                                    ServerAuditAction::None => {}
                                    ServerAuditAction::OpenTab(t) => self.open_tab(t),
                                    ServerAuditAction::LaunchDbServer => {
                                        let p = self.snap.live_company_file.clone();
                                        match self.startup.host_company_on_server(&p, true) {
                                            Ok(msg) => self.snap.status_message = msg,
                                            Err(err) => self.snap.status_message = err,
                                        }
                                    }
                                }
                            }
                        });
                    });
            });

        render_print_preview_modal(ctx, &mut self.print_preview, self.printer.as_ref(), &pal);
        if self.print_preview.open_designer_requested {
            self.print_preview.open_designer_requested = false;
            self.open_tab(OpenTab::FormDesigner);
        }

        // Quick Find modal (Ctrl+F)
        if self.find_modal_open {
            let mut open = self.find_modal_open;
            egui::Window::new("Find Transactions & Lists (Ctrl+F)")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Search Customers / Vendors / Invoices:");
                        ui.text_edit_singleline(&mut self.find_query);
                    });
                    ui.separator();
                    let q = self.find_query.to_ascii_lowercase();
                    let mut pick_cust: Option<String> = None;
                    let mut pick_vend: Option<String> = None;
                    let mut pick_inv: Option<(usize, String)> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("fb_quick_find_scroll")
                        .max_height(360.0)
                        .show(ui, |ui| {
                            for c in self
                                .snap
                                .customers
                                .iter()
                                .filter(|c| q.is_empty() || c.name.to_ascii_lowercase().contains(&q))
                                .take(18)
                            {
                                if ui
                                    .selectable_label(false, format!("[Customer] {} ({})", c.name, c.balance))
                                    .clicked()
                                {
                                    pick_cust = Some(c.list_id.clone());
                                }
                            }
                            for v in self
                                .snap
                                .vendors
                                .iter()
                                .filter(|v| q.is_empty() || v.name.to_ascii_lowercase().contains(&q))
                                .take(10)
                            {
                                if ui
                                    .selectable_label(false, format!("[Vendor] {} ({})", v.name, v.balance))
                                    .clicked()
                                {
                                    pick_vend = Some(v.list_id.clone());
                                }
                            }
                            for (idx, inv) in self
                                .snap
                                .invoices
                                .iter()
                                .enumerate()
                                .filter(|(_, inv)| {
                                    q.is_empty()
                                        || inv.header.ref_number.to_ascii_lowercase().contains(&q)
                                        || inv.header.entity_name.to_ascii_lowercase().contains(&q)
                                })
                                .take(30)
                            {
                                if ui
                                    .selectable_label(
                                        false,
                                        format!(
                                            "[Invoice #{}] {} - {}",
                                            inv.header.ref_number, inv.header.entity_name, inv.total
                                        ),
                                    )
                                    .clicked()
                                {
                                    pick_inv = Some((idx, inv.header.ref_number.clone()));
                                }
                            }
                        });
                    if let Some(cid) = pick_cust {
                        self.customer_center.selected_id = Some(cid.clone());
                        self.bridge.send(RpcRequest::GetCustomerTxns { customer_id: cid });
                        self.open_tab(OpenTab::CustomerCenter);
                        self.find_modal_open = false;
                    } else if let Some(vid) = pick_vend {
                        self.vendor_center.selected_id = Some(vid);
                        self.open_tab(OpenTab::VendorCenter);
                        self.find_modal_open = false;
                    } else if let Some((idx, ref_num)) = pick_inv {
                        let tid = self
                            .snap
                            .invoices
                            .get(idx)
                            .map(|inv| inv.header.txn_id.clone());
                        self.open_invoice_ref(ref_num, tid);
                        self.find_modal_open = false;
                    }
                });
            if !open {
                self.find_modal_open = false;
            }
        }

        if self.email_modal_open {
            let mut open = self.email_modal_open;
            egui::Window::new("Email Invoice")
                .open(&mut open)
                .collapsible(false)
                .default_width(520.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("To:");
                        ui.add(egui::TextEdit::singleline(&mut self.email_to).desired_width(420.0));
                    });
                    ui.horizontal(|ui| {
                        ui.label("Subject:");
                        ui.add(egui::TextEdit::singleline(&mut self.email_subject).desired_width(400.0));
                    });
                    ui.add(egui::TextEdit::multiline(&mut self.email_body).desired_rows(7).desired_width(480.0));
                    if let Some((ok, mode, msg)) = &self.snap.last_email_result {
                        ui.label(
                            RichText::new(format!("[{mode}] {msg}"))
                                .small()
                                .color(if *ok { pal.green_dark } else { pal.danger_red }),
                        );
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        let to_trimmed = self.email_to.trim().to_string();
                        let to_valid = !to_trimmed.is_empty() && to_trimmed.contains('@');
                        if ui
                            .add(egui::Button::new(RichText::new("Open Editable Draft in Outlook").color(pal.on_accent)).fill(pal.green))
                            .clicked()
                        {
                            if !to_valid {
                                self.snap.last_email_result = Some((
                                    false,
                                    "Validation".into(),
                                    "Enter a valid recipient email address first.".into(),
                                ));
                            } else {
                                let inv = self.invoice_form.build_invoice_with_snap(&self.snap);
                                let doc = build_invoice_doc_branded(&self.branding, &inv);
                                match self.printer.email_pdf_draft(&doc, &to_trimmed) {
                                    Ok(msg) => {
                                        self.snap.last_email_result =
                                            Some((true, "Outlook Draft + PDF".into(), msg));
                                    }
                                    Err(e) => {
                                        self.snap.last_email_result =
                                            Some((false, "Outlook Draft".into(), e));
                                    }
                                }
                            }
                        }
                        if ui.button("Send via O365 Graph").clicked() {
                            if !to_valid {
                                self.snap.last_email_result = Some((
                                    false,
                                    "Validation".into(),
                                    "Enter a valid recipient email address first.".into(),
                                ));
                            } else {
                                self.bridge.send(RpcRequest::EmailInvoice {
                                    invoice_ref: self.invoice_form.invoice_no.clone(),
                                    to_email: to_trimmed,
                                    subject: self.email_subject.clone(),
                                    body: self.email_body.clone(),
                                    use_o365_graph: true,
                                });
                            }
                        }
                        if ui.button("Close").clicked() {
                            self.email_modal_open = false;
                        }
                    });
                });
            if !open {
                self.email_modal_open = false;
            }
        }

        if self.updater_modal_open {
            let mut open = self.updater_modal_open;
            egui::Window::new("Gantry\u{2122} Updater (Signed Release Channel)")
                .open(&mut open)
                .collapsible(false)
                .default_width(540.0)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.strong(format!("Installed Version: {FOSSBOOKS_VERSION}"));
                        ui.label(RichText::new(&self.updater_status).small().color(pal.text_muted));
                    });
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.label("Channel:");
                        egui::ComboBox::from_id_salt("upd_channel_cb")
                            .selected_text(&self.updater_settings.channel)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.updater_settings.channel, "stable".into(), "stable");
                                ui.selectable_value(&mut self.updater_settings.channel, "nightly".into(), "nightly");
                            });
                        if ui.button("Check Now").clicked() {
                            self.updater_status = "Checking feed...".into();
                            self.updater.check_now(self.updater_settings.clone());
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Feed URL/Path:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.updater_settings.feed_url)
                                .desired_width(400.0),
                        );
                    });
                    if let Some(rel) = self.update_available.clone() {
                        ui.separator();
                        egui::Frame::NONE
                            .fill(pal.form_bg)
                            .stroke(Stroke::new(1.0_f32, pal.green))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                ui.strong(RichText::new(format!("Available: {} ({})", rel.version, rel.tag)).color(pal.green_dark));
                                if !rel.notes.is_empty() {
                                    ui.label(RichText::new(&rel.notes).small());
                                }
                                ui.add_space(4.0);
                                if ui
                                    .add(egui::Button::new(RichText::new("Download, Verify SHA-256 & Stage Update").color(pal.on_accent)).fill(pal.green))
                                    .clicked()
                                {
                                    self.updater_status = "Downloading & verifying signature...".into();
                                    self.updater.download_and_install(self.updater_settings.clone(), rel);
                                }
                            });
                    }
                    if let Some((ver, path)) = &self.update_ready_restart {
                        ui.separator();
                        ui.label(RichText::new(format!("Staged v{ver} at {path}")).color(pal.green_dark));
                        if ui
                            .add(egui::Button::new(RichText::new("Exit App Now to Finish Update").color(pal.on_accent)).fill(pal.green))
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    ui.separator();
                    ui.strong("Tray Launcher & Startup");
                    let (mut with_fossbooks, mut with_windows) = self.updater.launcher_startup_prefs();
                    let fb_changed = ui
                        .checkbox(
                            &mut with_fossbooks,
                            "Start Tray Launcher when FOSSBooks opens",
                        )
                        .changed();
                    let win_changed = ui
                        .checkbox(
                            &mut with_windows,
                            "Start FOSSBooks Launcher with Windows (opt-in)",
                        )
                        .changed();
                    if fb_changed || win_changed {
                        match self.updater.set_launcher_startup_prefs(with_fossbooks, with_windows) {
                            Ok(msg) => self.updater_status = msg,
                            Err(e) => self.updater_status = format!("Startup error: {e}"),
                        }
                    }
                    if ui.button("Open Gantry\u{2122} Launcher").clicked() {
                        match self.updater.open_tray_launcher() {
                            Ok(msg) => self.updater_status = msg,
                            Err(e) => self.updater_status = format!("Launcher error: {e}"),
                        }
                    }
                });
            if !open {
                self.updater_modal_open = false;
            }
        }

        if self.about_modal_open {
            let mut open = self.about_modal_open;
            let app_label = self.branding.effective_app_name().to_string();
            egui::Window::new(format!("About {app_label}"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if let Some((_, tex)) = &self.custom_logo_tex {
                            ui.image((tex.id(), Vec2::new(72.0, 72.0)));
                        } else if let Some(tex) = &self.logo_tex {
                            ui.image((tex.id(), Vec2::new(72.0, 72.0)));
                        }
                        ui.vertical(|ui| {
                            ui.heading(format!("{app_label} ({FOSSBOOKS_VERSION})"));
                            ui.label("64-bit Rust Accounting & Wholesale Suite");
                            ui.label(format!("Publisher: {}", fossbooks_core::PUBLISHER_TM));
                            ui.label("License: AGPL-3.0-or-later");
                            ui.label(format!(
                                "Ledger Core: {} | Print: {}",
                                fossbooks_core::LEDGER_CORE_TM,
                                fossbooks_core::PRINT_ENGINE_TM
                            ));
                            ui.label(format!(
                                "Storage: {} v2 | RPC: {} | Updater: {}",
                                fossbooks_core::STORAGE_ENGINE_TM,
                                fossbooks_core::RPC_PROTOCOL_TM,
                                fossbooks_core::LAUNCHER_TM
                            ));
                            ui.label(format!("Active Source: {}", self.snap.transport.label()));
                            ui.label(format!("Theme Mode: {}", self.theme_mode.label()));
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(fossbooks_core::TRADEMARK_NOTICE)
                                    .small()
                                    .color(pal.text_muted),
                            );
                            ui.label(
                                RichText::new(fossbooks_core::THIRD_PARTY_DISCLAIMER)
                                    .small()
                                    .color(pal.text_muted),
                            );
                        });
                    });
                });
            if !open {
                self.about_modal_open = false;
            }
        }
    }
}
