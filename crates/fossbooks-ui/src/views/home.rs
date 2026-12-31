use crate::client::AppSnapshot;
use crate::icons::{paint_icon, QbIcon};
use crate::theme::QbPalette;
use crate::views::OpenTab;
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use fossbooks_core::{AccountType, Money};
use fossbooks_proto::SessionRole;

pub struct HomeState {
    pub active_subtab: usize,
    pub show_balances: bool,
}

impl Default for HomeState {
    fn default() -> Self {
        Self {
            active_subtab: 0,
            show_balances: true,
        }
    }
}

struct FlowCoord {
    origin: Pos2,
    sx: f32,
    sy: f32,
}

impl FlowCoord {
    fn p(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(self.origin.x + x * self.sx, self.origin.y + y * self.sy)
    }

    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(self.p(x, y), Vec2::new(w * self.sx, h * self.sy))
    }
}

fn draw_domain_box(
    ui: &mut egui::Ui,
    rect: Rect,
    title: &str,
    target: Option<OpenTab>,
    nav: &mut Option<OpenTab>,
    pal: &QbPalette,
) {
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(6), pal.card_bg);
    p.rect_stroke(
        rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, pal.domain_border),
        egui::StrokeKind::Inside,
    );

    let hdr_h = 22.0;
    let hdr_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), hdr_h));
    p.rect_filled(
        hdr_rect,
        CornerRadius {
            nw: 6,
            ne: 6,
            sw: 0,
            se: 0,
        },
        pal.band_header,
    );
    p.line_segment(
        [
            Pos2::new(hdr_rect.min.x, hdr_rect.max.y),
            Pos2::new(hdr_rect.max.x, hdr_rect.max.y),
        ],
        Stroke::new(1.0_f32, pal.domain_border),
    );

    if let Some(tab) = target {
        let resp = ui.allocate_rect(hdr_rect, Sense::click());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            ui.painter().text(
                Pos2::new(hdr_rect.min.x + 10.0, hdr_rect.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(11.5),
                pal.blue_accent,
            );
            ui.painter().text(
                Pos2::new(hdr_rect.max.x - 10.0, hdr_rect.center().y),
                Align2::RIGHT_CENTER,
                "Open Center >",
                FontId::proportional(10.0),
                pal.blue_accent,
            );
        } else {
            ui.painter().text(
                Pos2::new(hdr_rect.min.x + 10.0, hdr_rect.center().y),
                Align2::LEFT_CENTER,
                title,
                FontId::proportional(11.5),
                pal.domain_title,
            );
        }
        if resp.clicked() {
            *nav = Some(tab);
        }
    } else {
        p.text(
            Pos2::new(hdr_rect.min.x + 10.0, hdr_rect.center().y),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(11.5),
            pal.domain_title,
        );
    }
}

fn draw_flow_segment(p: &egui::Painter, a: Pos2, b: Pos2, arrow_at_end: bool, pal: &QbPalette) {
    p.line_segment([a, b], Stroke::new(4.0_f32, pal.flow_line));
    if arrow_at_end {
        let delta = b - a;
        if delta.length_sq() > 1.0 {
            let dir = delta.normalized();
            let perp = Vec2::new(-dir.y, dir.x);
            let tip = b;
            let p1 = tip - dir * 8.0 + perp * 4.5;
            let p2 = tip - dir * 8.0 - perp * 4.5;
            p.add(egui::Shape::convex_polygon(
                vec![tip, p1, p2],
                pal.flow_arrow,
                Stroke::NONE,
            ));
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn flow_node(
    ui: &mut egui::Ui,
    center: Pos2,
    icon: QbIcon,
    label: &str,
    has_dropdown: bool,
    target: OpenTab,
    nav: &mut Option<OpenTab>,
    pal: &QbPalette,
) {
    let hit = Rect::from_center_size(Pos2::new(center.x, center.y + 8.0), Vec2::new(82.0, 62.0));
    let resp = ui.allocate_rect(hit, Sense::click());
    let hovered = resp.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        let halo = Rect::from_center_size(Pos2::new(center.x, center.y + 6.0), Vec2::new(80.0, 60.0));
        ui.painter().rect_filled(halo, CornerRadius::same(6), pal.hover_halo);
        ui.painter().rect_stroke(
            halo,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, pal.hover_ring),
            egui::StrokeKind::Inside,
        );
    }

    let icon_rect = Rect::from_center_size(Pos2::new(center.x, center.y - 6.0), Vec2::new(32.0, 32.0));
    paint_icon(ui.painter(), icon_rect, icon, pal.is_dark);

    if has_dropdown {
        let cx = icon_rect.max.x + 5.0;
        let cy = icon_rect.max.y - 5.0;
        let tri = vec![
            Pos2::new(cx - 3.5, cy - 2.0),
            Pos2::new(cx + 3.5, cy - 2.0),
            Pos2::new(cx, cy + 2.5),
        ];
        ui.painter()
            .add(egui::Shape::convex_polygon(tri, pal.domain_title, Stroke::NONE));
    }

    let label_bg = if hovered { pal.hover_halo } else { pal.card_bg };
    let label_lines = label.lines().count().max(1) as f32;
    let label_rect = Rect::from_min_size(
        Pos2::new(center.x - 42.0, icon_rect.max.y + 2.0),
        Vec2::new(84.0, label_lines * 13.0 + 3.0),
    );
    ui.painter()
        .rect_filled(label_rect, CornerRadius::same(3), label_bg);

    ui.painter().text(
        Pos2::new(center.x, icon_rect.max.y + 4.0),
        Align2::CENTER_TOP,
        label,
        FontId::proportional(10.5),
        if hovered { pal.blue_accent } else { pal.text_label },
    );

    if resp.clicked() {
        *nav = Some(target);
    }
}

pub fn render_home(
    ui: &mut egui::Ui,
    state: &mut HomeState,
    snap: &AppSnapshot,
    pal: &QbPalette,
) -> Option<OpenTab> {
    let mut nav: Option<OpenTab> = None;

    egui::Frame::NONE
        .fill(pal.ribbon_bg)
        .stroke(Stroke::new(1.0_f32, pal.domain_border))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(10, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                for (idx, title, ic) in [
                    (0usize, "Home", QbIcon::Home),
                    (1usize, "Insights", QbIcon::Insights),
                ] {
                    let active = state.active_subtab == idx;
                    let fill = if active { pal.card_bg } else { pal.ribbon_bg };
                    let stroke = if active {
                        Stroke::new(1.0_f32, pal.green)
                    } else {
                        Stroke::new(1.0_f32, pal.domain_border)
                    };
                    egui::Frame::NONE
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(egui::Margin::symmetric(9, 3))
                        .show(ui, |ui| {
                            let resp = ui
                                .horizontal(|ui| {
                                    let (ir, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                                    paint_icon(ui.painter(), ir, ic, pal.is_dark);
                                    ui.label(
                                        RichText::new(title)
                                            .size(11.5)
                                            .strong()
                                            .color(if active { pal.green_dark } else { pal.text }),
                                    );
                                })
                                .response
                                .interact(Sense::click());
                            if resp.clicked() {
                                state.active_subtab = idx;
                            }
                        });
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new(&snap.metrics.company_name)
                        .strong()
                        .size(12.5)
                        .color(pal.domain_title),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let toggle_lbl = if state.show_balances {
                        "Hide Account Balances >>"
                    } else {
                        "<< Show Account Balances"
                    };
                    if ui.small_button(toggle_lbl).clicked() {
                        state.show_balances = !state.show_balances;
                    }
                    ui.label(RichText::new(&snap.metrics.edition).small().color(pal.text_muted));
                });
            });
        });

    ui.add_space(6.0);

    if state.active_subtab == 1 {
        render_insights_subtab(ui, snap, pal);
        return nav;
    }

    let avail = ui.available_size();
    let bal_w = if state.show_balances { 246.0 } else { 0.0 };
    let gap = if state.show_balances { 8.0 } else { 0.0 };
    let flow_w = (avail.x - bal_w - gap).max(760.0);
    let flow_h = avail.y.max(580.0);

    ui.horizontal_top(|ui| {
        egui::Frame::NONE
            .fill(pal.workspace_bg)
            .inner_margin(egui::Margin::ZERO)
            .show(ui, |ui| {
                let (canvas_rect, _) =
                    ui.allocate_exact_size(Vec2::new(flow_w, flow_h), Sense::hover());

                let fc = FlowCoord {
                    origin: canvas_rect.min,
                    sx: canvas_rect.width() / 490.0,
                    sy: canvas_rect.height() / 266.0,
                };

                draw_domain_box(
                    ui,
                    fc.rect(0.0, 0.0, 366.0, 80.0),
                    "VENDORS",
                    Some(OpenTab::VendorCenter),
                    &mut nav,
                    pal,
                );
                draw_domain_box(
                    ui,
                    fc.rect(0.0, 84.0, 366.0, 118.0),
                    "CUSTOMERS",
                    Some(OpenTab::CustomerCenter),
                    &mut nav,
                    pal,
                );
                draw_domain_box(
                    ui,
                    fc.rect(0.0, 206.0, 366.0, 60.0),
                    "EMPLOYEES",
                    Some(OpenTab::EmployeeCenter),
                    &mut nav,
                    pal,
                );
                draw_domain_box(
                    ui,
                    fc.rect(372.0, 0.0, 118.0, 108.0),
                    "COMPANY",
                    Some(OpenTab::ServerAudit),
                    &mut nav,
                    pal,
                );
                draw_domain_box(
                    ui,
                    fc.rect(372.0, 112.0, 118.0, 154.0),
                    "BANKING",
                    Some(OpenTab::ChartOfAccounts),
                    &mut nav,
                    pal,
                );

                // VENDORS
                let p_po = fc.p(46.0, 28.0);
                let p_recv = fc.p(142.0, 28.0);
                let p_bills_inv = fc.p(238.0, 28.0);
                let p_sales_tax = fc.p(334.0, 28.0);
                let p_enter_bills = fc.p(99.0, 61.0);
                let p_pay_bills = fc.p(322.0, 61.0);
                let cp_v_recv = fc.p(99.0, 28.0);
                let cp_v_pb = fc.p(238.0, 61.0);

                // CUSTOMERS
                let p_so = fc.p(46.0, 108.0);
                let p_sales_rcpt = fc.p(268.0, 108.0);
                let p_est = fc.p(46.0, 145.0);
                let p_inv = fc.p(99.0, 145.0);
                let p_recv_pmt = fc.p(250.0, 145.0);
                let p_stmt_chg = fc.p(129.0, 181.0);
                let p_fin_chg = fc.p(178.0, 181.0);
                let p_stmts = fc.p(226.0, 181.0);
                let p_refunds = fc.p(330.0, 181.0);
                let cp_c_so_inv = fc.p(99.0, 108.0);
                let cp_c_stmt = fc.p(223.0, 145.0);
                let cp_c_sr = fc.p(268.0, 145.0);

                // EMPLOYEES
                let p_pr_center = fc.p(46.0, 238.0);
                let p_time = fc.p(99.0, 238.0);
                let p_pay_emp = fc.p(174.0, 238.0);
                let p_pay_liab = fc.p(244.0, 238.0);
                let p_pr_forms = fc.p(318.0, 238.0);

                // COMPANY
                let p_coa = fc.p(402.0, 29.0);
                let p_inv_act = fc.p(459.0, 29.0);
                let p_items = fc.p(402.0, 58.0);
                let p_adj_qty = fc.p(459.0, 58.0);
                let p_whse = fc.p(402.0, 88.0);
                let p_srv_audit = fc.p(459.0, 88.0);

                // BANKING
                let p_dep = fc.p(402.0, 145.0);
                let p_recon = fc.p(459.0, 145.0);
                let p_wcheck = fc.p(402.0, 191.0);
                let p_creg = fc.p(459.0, 191.0);
                let p_pcheck = fc.p(402.0, 237.0);
                let p_cc = fc.p(459.0, 237.0);

                let lp = ui.painter();
                draw_flow_segment(lp, p_po, cp_v_recv, false, pal);
                draw_flow_segment(lp, cp_v_recv, Pos2::new(p_recv.x - 19.0, p_recv.y), true, pal);
                draw_flow_segment(
                    lp,
                    Pos2::new(p_recv.x + 19.0, p_recv.y),
                    Pos2::new(p_bills_inv.x - 19.0, p_bills_inv.y),
                    true,
                    pal,
                );
                draw_flow_segment(lp, p_bills_inv, cp_v_pb, false, pal);
                draw_flow_segment(lp, p_enter_bills, cp_v_pb, false, pal);
                draw_flow_segment(lp, cp_v_pb, Pos2::new(p_pay_bills.x - 19.0, p_pay_bills.y), true, pal);

                draw_flow_segment(lp, p_po, Pos2::new(p_so.x, p_so.y - 18.0), true, pal);
                draw_flow_segment(lp, p_so, Pos2::new(p_est.x, p_est.y - 18.0), true, pal);
                draw_flow_segment(lp, p_est, Pos2::new(p_inv.x - 19.0, p_inv.y), true, pal);

                draw_flow_segment(lp, p_enter_bills, cp_c_so_inv, false, pal);
                draw_flow_segment(lp, p_so, cp_c_so_inv, false, pal);
                draw_flow_segment(lp, cp_c_so_inv, Pos2::new(p_inv.x, p_inv.y - 18.0), true, pal);

                draw_flow_segment(lp, p_inv, Pos2::new(p_recv_pmt.x - 19.0, p_recv_pmt.y), true, pal);
                draw_flow_segment(lp, p_recv_pmt, Pos2::new(p_dep.x - 19.0, p_dep.y), true, pal);
                draw_flow_segment(lp, p_sales_rcpt, cp_c_sr, false, pal);

                draw_flow_segment(
                    lp,
                    p_stmt_chg,
                    Pos2::new(p_fin_chg.x - 19.0, p_fin_chg.y),
                    true,
                    pal,
                );
                draw_flow_segment(lp, p_fin_chg, Pos2::new(p_stmts.x - 19.0, p_stmts.y), true, pal);
                draw_flow_segment(lp, p_stmts, Pos2::new(cp_c_stmt.x, cp_c_stmt.y + 2.0), false, pal);

                draw_flow_segment(lp, p_inv, Pos2::new(p_time.x, p_time.y - 18.0), true, pal);
                draw_flow_segment(lp, p_time, Pos2::new(p_pay_emp.x - 19.0, p_pay_emp.y), true, pal);
                draw_flow_segment(
                    lp,
                    p_pay_emp,
                    Pos2::new(p_pay_liab.x - 19.0, p_pay_liab.y),
                    true,
                    pal,
                );
                draw_flow_segment(
                    lp,
                    p_pay_liab,
                    Pos2::new(p_pr_forms.x - 19.0, p_pr_forms.y),
                    true,
                    pal,
                );

                // Nodes
                flow_node(ui, p_po, QbIcon::PurchaseOrders, "Purchase\nOrders", false, OpenTab::PurchaseOrders, &mut nav, pal);
                flow_node(ui, p_recv, QbIcon::ReceiveInventory, "Receive\nInventory", true, OpenTab::Bills, &mut nav, pal);
                flow_node(ui, p_bills_inv, QbIcon::BillsAgainstInv, "Enter Bills\nAgainst Inv.", false, OpenTab::Bills, &mut nav, pal);
                flow_node(ui, p_sales_tax, QbIcon::SalesTax, "Manage\nSales Tax", false, OpenTab::ReportCenter, &mut nav, pal);
                flow_node(ui, p_enter_bills, QbIcon::EnterBills, "Enter Bills", false, OpenTab::Bills, &mut nav, pal);
                flow_node(ui, p_pay_bills, QbIcon::PayBills, "Pay Bills", false, OpenTab::Bills, &mut nav, pal);

                flow_node(ui, p_so, QbIcon::SalesOrders, "Sales Orders", false, OpenTab::SalesOrders, &mut nav, pal);
                flow_node(ui, p_sales_rcpt, QbIcon::SalesReceipt, "Create Sales\nReceipts", false, OpenTab::CreateInvoice, &mut nav, pal);
                flow_node(ui, p_est, QbIcon::Estimates, "Estimates", false, OpenTab::SalesOrders, &mut nav, pal);
                flow_node(ui, p_inv, QbIcon::Invoice, "Create\nInvoices", false, OpenTab::CreateInvoice, &mut nav, pal);
                flow_node(ui, p_recv_pmt, QbIcon::ReceivePayments, "Receive\nPayments", false, OpenTab::ReceivePayments, &mut nav, pal);
                flow_node(ui, p_stmt_chg, QbIcon::StatementCharges, "Statement\nCharges", false, OpenTab::CustomerCenter, &mut nav, pal);
                flow_node(ui, p_fin_chg, QbIcon::FinanceCharges, "Finance\nCharges", false, OpenTab::ReportCenter, &mut nav, pal);
                flow_node(ui, p_stmts, QbIcon::Statements, "Statements", false, OpenTab::CustomerCenter, &mut nav, pal);
                flow_node(ui, p_refunds, QbIcon::Refunds, "Refunds &\nCredits", false, OpenTab::CustomerCenter, &mut nav, pal);

                flow_node(ui, p_pr_center, QbIcon::PayrollCenter, "Payroll\nCenter", false, OpenTab::EmployeeCenter, &mut nav, pal);
                flow_node(ui, p_time, QbIcon::EnterTime, "Enter Time", false, OpenTab::EmployeeCenter, &mut nav, pal);
                flow_node(ui, p_pay_emp, QbIcon::PayEmployees, "Pay\nEmployees", false, OpenTab::EmployeeCenter, &mut nav, pal);
                flow_node(ui, p_pay_liab, QbIcon::PayLiabilities, "Pay\nLiabilities", false, OpenTab::Bills, &mut nav, pal);
                flow_node(ui, p_pr_forms, QbIcon::PayrollForms, "Process Payroll\nForms", false, OpenTab::ReportCenter, &mut nav, pal);

                flow_node(ui, p_coa, QbIcon::ChartOfAccounts, "Chart of\nAccounts", false, OpenTab::ChartOfAccounts, &mut nav, pal);
                flow_node(ui, p_inv_act, QbIcon::InventoryActivities, "Inventory\nActivities", true, OpenTab::ItemList, &mut nav, pal);
                flow_node(ui, p_items, QbIcon::Items, "Items &\nServices", false, OpenTab::ItemList, &mut nav, pal);
                flow_node(ui, p_adj_qty, QbIcon::AdjustQty, "Adjust Qty/\nValue", false, OpenTab::ItemList, &mut nav, pal);
                flow_node(ui, p_whse, QbIcon::Warehouse, "Warehouse\nSites", false, OpenTab::ItemList, &mut nav, pal);
                flow_node(ui, p_srv_audit, QbIcon::ServerAudit, "DB Server\n& Audit", false, OpenTab::ServerAudit, &mut nav, pal);

                flow_node(ui, p_dep, QbIcon::RecordDeposits, "Record\nDeposits", false, OpenTab::Banking, &mut nav, pal);
                flow_node(ui, p_recon, QbIcon::Reconcile, "Reconcile", false, OpenTab::Banking, &mut nav, pal);
                flow_node(ui, p_wcheck, QbIcon::WriteChecks, "Write\nChecks", false, OpenTab::Banking, &mut nav, pal);
                flow_node(ui, p_creg, QbIcon::CheckRegister, "Check\nRegister", false, OpenTab::Banking, &mut nav, pal);
                flow_node(ui, p_pcheck, QbIcon::PrintChecks, "Print\nChecks", false, OpenTab::Banking, &mut nav, pal);
                flow_node(ui, p_cc, QbIcon::CreditCard, "Journal\nEntries", false, OpenTab::JournalEntry, &mut nav, pal);
            });

        if state.show_balances {
            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::ZERO)
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(bal_w);
                        ui.set_min_height(flow_h);

                        egui::Frame::NONE
                            .fill(pal.band_header)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_min_width(bal_w - 20.0);
                                ui.label(
                                    RichText::new("ACCOUNT BALANCES")
                                        .strong()
                                        .size(11.5)
                                        .color(pal.domain_title),
                                );
                            });
                        ui.add_space(4.0);
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.set_width(bal_w - 20.0);
                                for acct in snap
                                    .accounts
                                    .iter()
                                    .filter(|a| {
                                        matches!(
                                            a.account_type,
                                            AccountType::Bank
                                                | AccountType::AccountsReceivable
                                                | AccountType::AccountsPayable
                                        ) || a.account_number == "12100"
                                    })
                                    .take(7)
                                {
                                    let row_w = (bal_w - 20.0).max(40.0);
                                    ui.allocate_ui(Vec2::new(row_w, 17.0), |ui| {
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(RichText::new(acct.balance.to_string()).size(11.0));
                                            let rem = (ui.available_width() - 6.0).max(20.0);
                                            ui.allocate_ui_with_layout(
                                                Vec2::new(rem, 16.0),
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    ui.add(
                                                        egui::Label::new(RichText::new(&acct.name).size(11.0))
                                                            .truncate(),
                                                    )
                                                    .on_hover_text(&acct.name);
                                                },
                                            );
                                        });
                                    });
                                    ui.add_space(2.0);
                                }
                            });

                        ui.add_space(6.0);
                        egui::Frame::NONE
                            .fill(pal.band_header)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_min_width(bal_w - 20.0);
                                ui.label(
                                    RichText::new("WHOLESALE SUMMARY")
                                        .strong()
                                        .size(11.5)
                                        .color(pal.domain_title),
                                );
                            });
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(bal_w - 20.0);
                                let ar_acct: Option<Money> = snap
                                    .accounts
                                    .iter()
                                    .find(|a| a.account_type == AccountType::AccountsReceivable && a.balance.cents() != 0)
                                    .map(|a| a.balance);
                                let open_ar = ar_acct.unwrap_or_else(|| {
                                    Money(snap.customers.iter().map(|c| c.balance.cents()).sum())
                                });
                                let cust_cnt = snap.metrics.customer_count.max(snap.customers.len() as u64);
                                let item_cnt = snap.metrics.item_count.max(snap.items.len() as u64);
                                let inv_cnt = snap.metrics.invoice_count.max(snap.invoices.len() as u64);
                                let rows = [
                                    ("Customers", cust_cnt.to_string()),
                                    ("Items & SKUs", item_cnt.to_string()),
                                    ("Total Invoices", inv_cnt.to_string()),
                                    ("Open AR", open_ar.to_string()),
                                    ("GL Accounts", snap.accounts.len().to_string()),
                                    ("Urðarbrunnr Seq", snap.metrics.audit_seq.to_string()),
                                ];
                                for (k, v) in rows {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(k).size(11.5).color(pal.text_muted));
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.monospace(RichText::new(v).size(11.5));
                                        });
                                    });
                                    ui.add_space(2.0);
                                }
                            });

                        ui.add_space(6.0);
                        egui::Frame::NONE
                            .fill(pal.band_header)
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.set_min_width(bal_w - 20.0);
                                ui.label(
                                    RichText::new("ACTIVE COMPANY USERS")
                                        .strong()
                                        .size(11.5)
                                        .color(pal.domain_title),
                                );
                            });
                        egui::Frame::NONE
                            .inner_margin(egui::Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(bal_w - 20.0);
                                let qb_users: Vec<_> = snap
                                    .sessions
                                    .iter()
                                    .filter(|s| s.role == SessionRole::QbLiveFileUser)
                                    .collect();
                                if qb_users.is_empty() {
                                    ui.label(
                                        RichText::new("No active .QBW users reported")
                                            .size(11.0)
                                            .color(pal.text_muted),
                                    );
                                } else {
                                    for s in qb_users {
                                        egui::Frame::NONE
                                            .fill(pal.form_bg)
                                            .stroke(Stroke::new(1.0_f32, pal.domain_border))
                                            .corner_radius(CornerRadius::same(4))
                                            .inner_margin(egui::Margin::symmetric(7, 4))
                                            .show(ui, |ui| {
                                                ui.set_width((bal_w - 36.0).max(60.0));
                                                ui.horizontal(|ui| {
                                                    let (dot, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                                                    ui.painter().circle_filled(dot.center(), 3.5, pal.green);
                                                    ui.strong(RichText::new(&s.username).size(11.5).color(pal.text));
                                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                        if ui.small_button("Chat").clicked() {
                                                            nav = Some(OpenTab::TeamChat);
                                                        }
                                                    });
                                                });
                                                ui.label(
                                                    RichText::new(format!("{} | {}", s.workstation, s.active_view))
                                                        .small()
                                                        .color(pal.text_muted),
                                                );
                                            });
                                        ui.add_space(3.0);
                                    }
                                }

                                ui.add_space(4.0);
                                ui.separator();
                                ui.label(
                                    RichText::new("THIS WORKSTATION & DATA")
                                        .small()
                                        .strong()
                                        .color(pal.domain_title),
                                );
                                let self_sess = snap.sessions.iter().find(|s| {
                                    matches!(
                                        s.role,
                                        SessionRole::FossBooksReadOnlyViewer | SessionRole::FossBooksUser
                                    )
                                });
                                if let Some(me) = self_sess {
                                    ui.label(
                                        RichText::new(format!("{} @ {}", me.username, me.workstation))
                                            .size(11.0)
                                            .color(pal.text),
                                    );
                                    ui.label(
                                        RichText::new(&me.active_view)
                                            .small()
                                            .color(if snap.write_guard_read_only {
                                                pal.warn_amber
                                            } else {
                                                pal.green_dark
                                            }),
                                    );
                                }
                                ui.label(
                                    RichText::new(format!("Read via: {}", snap.transport.label()))
                                        .small()
                                        .color(pal.text_muted),
                                );
                                ui.add_space(3.0);
                                ui.horizontal(|ui| {
                                    if ui.small_button("Data Provenance >>").clicked() {
                                        nav = Some(OpenTab::ServerAudit);
                                    }
                                    if ui.small_button("Team Chat >>").clicked() {
                                        nav = Some(OpenTab::TeamChat);
                                    }
                                });
                            });
                    });
                });
        }
    });

    nav
}

fn render_insights_subtab(ui: &mut egui::Ui, snap: &AppSnapshot, pal: &QbPalette) {
    let ar_cents = snap
        .accounts
        .iter()
        .find(|a| a.account_type == AccountType::AccountsReceivable && a.balance.cents() != 0)
        .map(|a| a.balance.cents())
        .unwrap_or_else(|| snap.customers.iter().map(|c| c.balance.cents()).sum());
    let cust_cnt = snap.metrics.customer_count.max(snap.customers.len() as u64);
    let item_cnt = snap.metrics.item_count.max(snap.items.len() as u64);
    let inv_cnt = snap.metrics.invoice_count.max(snap.invoices.len() as u64);

    ui.columns(4, |cols| {
        for (idx, (title, val, sub, col)) in [
            ("OPEN RECEIVABLES", Money(ar_cents).to_string(), format!("{cust_cnt} customers"), pal.green),
            ("TOTAL INVOICES / ORDERS", inv_cnt.to_string(), format!("{} recently loaded", snap.invoices.len()), pal.blue_accent),
            ("ACTIVE INVENTORY SKUs", item_cnt.to_string(), format!("{} GL accounts", snap.accounts.len()), pal.warn_amber),
            ("URDARBRUNNR LEDGER", format!("#{}", snap.metrics.audit_seq), format!("{} active seats", snap.sessions.len().max(1)), pal.green_dark),
        ]
        .into_iter()
        .enumerate()
        {
            egui::Frame::NONE
                .fill(pal.card_bg)
                .stroke(Stroke::new(1.0_f32, pal.domain_border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(12))
                .show(&mut cols[idx], |ui| {
                    ui.label(RichText::new(title).small().strong().color(pal.text_muted));
                    ui.add_space(4.0);
                    ui.label(RichText::new(val).size(20.0).strong().color(col));
                    ui.add_space(2.0);
                    ui.label(RichText::new(sub).small().color(pal.text_muted));
                });
        }
    });
}
