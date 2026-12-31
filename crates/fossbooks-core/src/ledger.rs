use crate::entities::{
    Account, Bill, BillPayment, CheckTxn, DepositTxn, InventoryAdjustment, Invoice, Item,
    ItemKind, JournalEntry, ReceivePayment, TxnKind,
};
use crate::error::CoreError;
use crate::money::Money;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GlLine {
    pub account_id: String,
    pub debit: Money,
    pub credit: Money,
    pub memo: String,
    pub entity_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalPosting {
    pub seq: u64,
    pub txn_id: String,
    pub txn_kind: TxnKind,
    pub txn_date: NaiveDate,
    pub posted_at: DateTime<Utc>,
    pub actor: String,
    pub lines: Vec<GlLine>,
}

impl JournalPosting {
    pub fn validate_balanced(&self) -> Result<(), CoreError> {
        if self.lines.is_empty() {
            return Err(CoreError::EmptyPosting);
        }
        let mut debits: i64 = 0;
        let mut credits: i64 = 0;
        for ln in &self.lines {
            if ln.debit.cents() < 0 || ln.credit.cents() < 0 {
                return Err(CoreError::Validation(format!(
                    "GL line for account '{}' cannot have negative debit ({}) or credit ({})",
                    ln.account_id, ln.debit, ln.credit
                )));
            }
            debits = debits
                .checked_add(ln.debit.cents())
                .ok_or(CoreError::MoneyOverflow)?;
            credits = credits
                .checked_add(ln.credit.cents())
                .ok_or(CoreError::MoneyOverflow)?;
        }
        if debits != credits {
            return Err(CoreError::UnbalancedEntry { debits, credits });
        }
        Ok(())
    }
}

fn debit_or_credit(amount: Money, positive_is_debit: bool) -> Result<(Money, Money), CoreError> {
    let abs = amount
        .cents()
        .checked_abs()
        .map(Money)
        .ok_or(CoreError::MoneyOverflow)?;
    let is_debit = if amount.cents() >= 0 {
        positive_is_debit
    } else {
        !positive_is_debit
    };
    if is_debit {
        Ok((abs, Money::ZERO))
    } else {
        Ok((Money::ZERO, abs))
    }
}

/// Builds balanced double-entry GL lines for an Invoice:
/// DR Accounts Receivable (total), CR Income per line, CR Sales Tax Payable (tax),
/// plus DR COGS / CR Inventory Asset for Inventory/Assembly items.
pub fn post_invoice(
    seq: u64,
    inv: &Invoice,
    items_by_id: &BTreeMap<String, Item>,
    ar_account_id: &str,
    sales_tax_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    post_invoice_with_income_default(
        seq,
        inv,
        items_by_id,
        ar_account_id,
        sales_tax_account_id,
        "acct-sales",
        actor,
    )
}

pub fn post_invoice_with_income_default(
    seq: u64,
    inv: &Invoice,
    items_by_id: &BTreeMap<String, Item>,
    ar_account_id: &str,
    sales_tax_account_id: &str,
    default_income_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    let mut lines = Vec::new();
    let (ar_dr, ar_cr) = debit_or_credit(inv.total, true)?;
    lines.push(GlLine {
        account_id: ar_account_id.to_string(),
        debit: ar_dr,
        credit: ar_cr,
        memo: format!("Invoice #{}", inv.header.ref_number),
        entity_id: Some(inv.header.entity_id.clone()),
    });

    for ln in &inv.lines {
        if ln.amount.cents() == 0 {
            continue;
        }
        let item = items_by_id.get(&ln.item_id);
        let inc_acct = item
            .map(|i| i.income_account_id.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(default_income_account_id);

        let (inc_dr, inc_cr) = debit_or_credit(ln.amount, false)?;
        lines.push(GlLine {
            account_id: inc_acct.to_string(),
            debit: inc_dr,
            credit: inc_cr,
            memo: ln.description.clone(),
            entity_id: Some(inv.header.entity_id.clone()),
        });

        if let Some(it) = item {
            if matches!(it.kind, ItemKind::Inventory | ItemKind::InventoryAssembly)
                && it.purchase_cost.cents() > 0
                && ln.qty_millis != 0
                && !it.cogs_account_id.trim().is_empty()
                && !it.asset_account_id.trim().is_empty()
            {
                let cogs_amt = it.purchase_cost.mul_qty_millis(ln.qty_millis)?;
                if cogs_amt.cents() != 0 {
                    let (cogs_dr, cogs_cr) = debit_or_credit(cogs_amt, true)?;
                    let (inv_dr, inv_cr) = debit_or_credit(cogs_amt, false)?;
                    lines.push(GlLine {
                        account_id: it.cogs_account_id.clone(),
                        debit: cogs_dr,
                        credit: cogs_cr,
                        memo: format!("COGS {}", it.name),
                        entity_id: Some(inv.header.entity_id.clone()),
                    });
                    lines.push(GlLine {
                        account_id: it.asset_account_id.clone(),
                        debit: inv_dr,
                        credit: inv_cr,
                        memo: format!("Inv Relief {}", it.name),
                        entity_id: Some(inv.header.entity_id.clone()),
                    });
                }
            }
        }
    }

    if inv.tax_amount.cents() != 0 {
        let (tax_dr, tax_cr) = debit_or_credit(inv.tax_amount, false)?;
        lines.push(GlLine {
            account_id: sales_tax_account_id.to_string(),
            debit: tax_dr,
            credit: tax_cr,
            memo: format!("Sales Tax Inv #{}", inv.header.ref_number),
            entity_id: Some(inv.header.entity_id.clone()),
        });
    }

    let posting = JournalPosting {
        seq,
        txn_id: inv.header.txn_id.clone(),
        txn_kind: TxnKind::Invoice,
        txn_date: inv.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines,
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_receive_payment(
    seq: u64,
    pmt: &ReceivePayment,
    ar_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    let (dep_dr, dep_cr) = debit_or_credit(pmt.total_amount, true)?;
    let (ar_dr, ar_cr) = debit_or_credit(pmt.total_amount, false)?;
    let posting = JournalPosting {
        seq,
        txn_id: pmt.header.txn_id.clone(),
        txn_kind: TxnKind::ReceivePayment,
        txn_date: pmt.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines: vec![
            GlLine {
                account_id: pmt.deposit_to_account_id.clone(),
                debit: dep_dr,
                credit: dep_cr,
                memo: format!("Payment {}", pmt.header.ref_number),
                entity_id: Some(pmt.header.entity_id.clone()),
            },
            GlLine {
                account_id: ar_account_id.to_string(),
                debit: ar_dr,
                credit: ar_cr,
                memo: format!("AR Payment {}", pmt.header.entity_name),
                entity_id: Some(pmt.header.entity_id.clone()),
            },
        ],
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_bill(
    seq: u64,
    bill: &Bill,
    items_by_id: &BTreeMap<String, Item>,
    default_expense_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    let mut lines = Vec::new();
    for ex in &bill.expense_lines {
        if ex.amount.cents() == 0 {
            continue;
        }
        let acct = if ex.account_id.is_empty() {
            default_expense_account_id
        } else {
            ex.account_id.as_str()
        };
        let (debit, credit) = if ex.amount.cents() >= 0 {
            (ex.amount, Money::ZERO)
        } else {
            (Money::ZERO, -ex.amount)
        };
        lines.push(GlLine {
            account_id: acct.to_string(),
            debit,
            credit,
            memo: if ex.memo.is_empty() {
                format!("Bill {}", bill.header.ref_number)
            } else {
                ex.memo.clone()
            },
            entity_id: Some(bill.header.entity_id.clone()),
        });
    }
    for ln in &bill.lines {
        if ln.amount.cents() == 0 {
            continue;
        }
        let target_acct = items_by_id
            .get(&ln.item_id)
            .map(|i| {
                if matches!(i.kind, ItemKind::Inventory | ItemKind::InventoryAssembly) {
                    i.asset_account_id.as_str()
                } else {
                    i.cogs_account_id.as_str()
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(default_expense_account_id);
        let (dr, cr) = debit_or_credit(ln.amount, true)?;
        lines.push(GlLine {
            account_id: target_acct.to_string(),
            debit: dr,
            credit: cr,
            memo: ln.description.clone(),
            entity_id: Some(bill.header.entity_id.clone()),
        });
    }
    let (ap_dr, ap_cr) = debit_or_credit(bill.total, false)?;
    lines.push(GlLine {
        account_id: bill.ap_account_id.clone(),
        debit: ap_dr,
        credit: ap_cr,
        memo: format!("Bill {}", bill.header.ref_number),
        entity_id: Some(bill.header.entity_id.clone()),
    });
    let posting = JournalPosting {
        seq,
        txn_id: bill.header.txn_id.clone(),
        txn_kind: TxnKind::Bill,
        txn_date: bill.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines,
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_bill_payment(
    seq: u64,
    pmt: &BillPayment,
    ap_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    let (ap_dr, ap_cr) = debit_or_credit(pmt.total_amount, true)?;
    let (bank_dr, bank_cr) = debit_or_credit(pmt.total_amount, false)?;
    let posting = JournalPosting {
        seq,
        txn_id: pmt.header.txn_id.clone(),
        txn_kind: TxnKind::BillPayment,
        txn_date: pmt.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines: vec![
            GlLine {
                account_id: ap_account_id.to_string(),
                debit: ap_dr,
                credit: ap_cr,
                memo: format!("Bill Payment {}", pmt.header.ref_number),
                entity_id: Some(pmt.header.entity_id.clone()),
            },
            GlLine {
                account_id: pmt.pay_from_account_id.clone(),
                debit: bank_dr,
                credit: bank_cr,
                memo: format!("Pay Bills {}", pmt.header.entity_name),
                entity_id: Some(pmt.header.entity_id.clone()),
            },
        ],
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_check(
    seq: u64,
    chk: &CheckTxn,
    items_by_id: &BTreeMap<String, Item>,
    default_expense_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    let mut lines = Vec::new();
    for ex in &chk.expense_lines {
        if ex.amount.cents() == 0 {
            continue;
        }
        let acct = if ex.account_id.is_empty() {
            default_expense_account_id
        } else {
            ex.account_id.as_str()
        };
        let (debit, credit) = if ex.amount.cents() >= 0 {
            (ex.amount, Money::ZERO)
        } else {
            (Money::ZERO, -ex.amount)
        };
        lines.push(GlLine {
            account_id: acct.to_string(),
            debit,
            credit,
            memo: if ex.memo.is_empty() {
                format!("Check {} - {}", chk.header.ref_number, chk.payee_name)
            } else {
                ex.memo.clone()
            },
            entity_id: Some(chk.header.entity_id.clone()),
        });
    }
    for ln in &chk.item_lines {
        if ln.amount.cents() == 0 {
            continue;
        }
        let target_acct = items_by_id
            .get(&ln.item_id)
            .map(|i| {
                if matches!(i.kind, ItemKind::Inventory | ItemKind::InventoryAssembly) {
                    i.asset_account_id.as_str()
                } else {
                    i.cogs_account_id.as_str()
                }
            })
            .filter(|s| !s.is_empty())
            .unwrap_or(default_expense_account_id);
        let (dr, cr) = debit_or_credit(ln.amount, true)?;
        lines.push(GlLine {
            account_id: target_acct.to_string(),
            debit: dr,
            credit: cr,
            memo: ln.description.clone(),
            entity_id: Some(chk.header.entity_id.clone()),
        });
    }
    let (bank_dr, bank_cr) = debit_or_credit(chk.total, false)?;
    lines.push(GlLine {
        account_id: chk.bank_account_id.clone(),
        debit: bank_dr,
        credit: bank_cr,
        memo: format!("Check #{} ({})", chk.header.ref_number, chk.payee_name),
        entity_id: Some(chk.header.entity_id.clone()),
    });
    let posting = JournalPosting {
        seq,
        txn_id: chk.header.txn_id.clone(),
        txn_kind: TxnKind::Check,
        txn_date: chk.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines,
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_deposit(seq: u64, dep: &DepositTxn, actor: &str) -> Result<JournalPosting, CoreError> {
    let mut lines = Vec::new();
    let (dep_dr, dep_cr) = debit_or_credit(dep.total, true)?;
    lines.push(GlLine {
        account_id: dep.deposit_to_account_id.clone(),
        debit: dep_dr,
        credit: dep_cr,
        memo: if dep.header.memo.is_empty() {
            format!("Deposit {}", dep.header.ref_number)
        } else {
            dep.header.memo.clone()
        },
        entity_id: None,
    });
    for dl in &dep.lines {
        if dl.amount.cents() == 0 {
            continue;
        }
        let (debit, credit) = if dl.amount.cents() >= 0 {
            (Money::ZERO, dl.amount)
        } else {
            (-dl.amount, Money::ZERO)
        };
        lines.push(GlLine {
            account_id: dl.from_account_id.clone(),
            debit,
            credit,
            memo: format!("{} ({})", dl.received_from, dl.memo),
            entity_id: None,
        });
    }
    let posting = JournalPosting {
        seq,
        txn_id: dep.header.txn_id.clone(),
        txn_kind: TxnKind::Deposit,
        txn_date: dep.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines,
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_inventory_adjustment(
    seq: u64,
    adj: &InventoryAdjustment,
    inv_asset_account_id: &str,
    actor: &str,
) -> Result<JournalPosting, CoreError> {
    let amt = adj
        .value_change
        .cents()
        .checked_abs()
        .map(Money)
        .ok_or(CoreError::MoneyOverflow)?;
    let (asset_dr, asset_cr, adj_dr, adj_cr) = if adj.value_change.cents() >= 0 {
        (amt, Money::ZERO, Money::ZERO, amt)
    } else {
        (Money::ZERO, amt, amt, Money::ZERO)
    };
    let memo = format!(
        "Inv Adj #{} {} ({:+0.2} units @ {})",
        adj.header.ref_number,
        adj.item_name,
        adj.qty_diff_millis as f64 / 1000.0,
        adj.site_name
    );
    let posting = JournalPosting {
        seq,
        txn_id: adj.header.txn_id.clone(),
        txn_kind: TxnKind::InventoryAdjustment,
        txn_date: adj.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines: vec![
            GlLine {
                account_id: inv_asset_account_id.to_string(),
                debit: asset_dr,
                credit: asset_cr,
                memo: memo.clone(),
                entity_id: Some(adj.item_id.clone()),
            },
            GlLine {
                account_id: adj.adjustment_account_id.clone(),
                debit: adj_dr,
                credit: adj_cr,
                memo,
                entity_id: Some(adj.item_id.clone()),
            },
        ],
    };
    posting.validate_balanced()?;
    Ok(posting)
}

pub fn post_journal_entry(seq: u64, je: &JournalEntry, actor: &str) -> Result<JournalPosting, CoreError> {
    let lines = je
        .lines
        .iter()
        .map(|l| GlLine {
            account_id: l.account_id.clone(),
            debit: l.debit,
            credit: l.credit,
            memo: l.memo.clone(),
            entity_id: None,
        })
        .collect();
    let posting = JournalPosting {
        seq,
        txn_id: je.header.txn_id.clone(),
        txn_kind: TxnKind::JournalEntry,
        txn_date: je.header.txn_date,
        posted_at: Utc::now(),
        actor: actor.to_string(),
        lines,
    };
    posting.validate_balanced()?;
    Ok(posting)
}

/// Applies a validated JournalPosting delta onto account balances respecting normal balance side.
/// Fails atomically without mutating any account if any GL line targets an empty or missing account ID.
pub fn apply_posting_to_accounts(
    accounts: &mut BTreeMap<String, Account>,
    posting: &JournalPosting,
) -> Result<(), CoreError> {
    posting.validate_balanced()?;
    let mut updates: Vec<(String, Money)> = Vec::with_capacity(posting.lines.len());
    let mut running: BTreeMap<String, i64> = BTreeMap::new();
    for ln in &posting.lines {
        if ln.account_id.trim().is_empty() {
            return Err(CoreError::Validation(
                "GL posting line has an empty account_id".into(),
            ));
        }
        let acct = accounts.get(&ln.account_id).ok_or_else(|| {
            CoreError::Validation(format!(
                "GL account '{}' does not exist in Chart of Accounts",
                ln.account_id
            ))
        })?;
        let cur = *running
            .entry(ln.account_id.clone())
            .or_insert_with(|| acct.balance.cents());
        let delta = if acct.account_type.is_debit_normal() {
            ln.debit
                .cents()
                .checked_sub(ln.credit.cents())
                .ok_or(CoreError::MoneyOverflow)?
        } else {
            ln.credit
                .cents()
                .checked_sub(ln.debit.cents())
                .ok_or(CoreError::MoneyOverflow)?
        };
        let next = cur.checked_add(delta).ok_or(CoreError::MoneyOverflow)?;
        running.insert(ln.account_id.clone(), next);
    }
    for (aid, cents) in running {
        updates.push((aid, Money(cents)));
    }
    for (aid, next_bal) in updates {
        if let Some(acct) = accounts.get_mut(&aid) {
            acct.balance = next_bal;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::starter::demo_dataset;

    #[test]
    fn unbalanced_posting_is_rejected() {
        let p = JournalPosting {
            seq: 1,
            txn_id: "t1".into(),
            txn_kind: TxnKind::JournalEntry,
            txn_date: NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            posted_at: Utc::now(),
            actor: "test".into(),
            lines: vec![
                GlLine { account_id: "a".into(), debit: Money(1000), credit: Money::ZERO, memo: String::new(), entity_id: None },
                GlLine { account_id: "b".into(), debit: Money::ZERO, credit: Money(900), memo: String::new(), entity_id: None },
            ],
        };
        assert!(matches!(p.validate_balanced(), Err(CoreError::UnbalancedEntry { debits: 1000, credits: 900 })));
    }

    #[test]
    fn demo_invoices_balance_on_gl() {
        let ds = demo_dataset();
        let items: BTreeMap<String, Item> = ds.items.into_iter().map(|i| (i.list_id.clone(), i)).collect();
        for (idx, inv) in ds.invoices.iter().enumerate() {
            let p = post_invoice(idx as u64 + 1, inv, &items, "acct-ar", "acct-salestax", "demo").unwrap();
            p.validate_balanced().unwrap();
        }
    }

    #[test]
    fn bill_check_deposit_and_inv_adj_balance_on_gl() {
        use crate::entities::{BillPaymentLine, DepositLine, ExpenseLine, TxnHeader};
        let ds = demo_dataset();
        let items: BTreeMap<String, Item> = ds.items.into_iter().map(|i| (i.list_id.clone(), i)).collect();
        let mut accts: BTreeMap<String, Account> = ds.accounts.into_iter().map(|a| (a.list_id.clone(), a)).collect();
        let today = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        let hdr = |id: &str, kind: TxnKind, r: &str| TxnHeader {
            txn_id: id.into(),
            edit_sequence: 1,
            kind,
            ref_number: r.into(),
            txn_date: today,
            due_date: Some(today),
            ship_date: None,
            entity_id: "v-1".into(),
            entity_name: "Test Vendor".into(),
            account_id: "acct-ap".into(),
            class_name: String::new(),
            po_number: String::new(),
            terms_name: "Net 30".into(),
            sales_rep: String::new(),
            ship_via: String::new(),
            fob: String::new(),
            memo: "test".into(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            is_closed: false,
        };

        let bill = Bill {
            header: hdr("b-1", TxnKind::Bill, "B-101"),
            ap_account_id: "acct-ap".into(),
            expense_lines: vec![ExpenseLine {
                account_id: "acct-freight".into(),
                account_name: "Freight".into(),
                amount: Money(12500),
                memo: "Inbound freight".into(),
                class_name: String::new(),
            }],
            lines: Vec::new(),
            total: Money(12500),
            amount_paid: Money::ZERO,
            balance_remaining: Money(12500),
            source_po_id: None,
        };
        let bp = post_bill(1, &bill, &items, "acct-cogs", "tester").unwrap();
        apply_posting_to_accounts(&mut accts, &bp).unwrap();

        let pay = BillPayment {
            header: hdr("bp-1", TxnKind::BillPayment, "CHK-201"),
            pay_from_account_id: "acct-checking".into(),
            payment_method: "Check".into(),
            total_amount: Money(12500),
            applied: vec![BillPaymentLine {
                bill_txn_id: "b-1".into(),
                bill_ref: "B-101".into(),
                vendor_name: "Test Vendor".into(),
                amount: Money(12500),
            }],
        };
        let bpp = post_bill_payment(2, &pay, "acct-ap", "tester").unwrap();
        apply_posting_to_accounts(&mut accts, &bpp).unwrap();

        let chk = CheckTxn {
            header: hdr("c-1", TxnKind::Check, "202"),
            bank_account_id: "acct-checking".into(),
            payee_name: "Local Power Co".into(),
            expense_lines: vec![ExpenseLine {
                account_id: "acct-utilities".into(),
                account_name: "Utilities".into(),
                amount: Money(4500),
                memo: "Electric".into(),
                class_name: String::new(),
            }],
            item_lines: Vec::new(),
            total: Money(4500),
            to_be_printed: false,
        };
        post_check(3, &chk, &items, "acct-cogs", "tester").unwrap().validate_balanced().unwrap();

        let dep = DepositTxn {
            header: hdr("d-1", TxnKind::Deposit, "DEP-1"),
            deposit_to_account_id: "acct-checking".into(),
            lines: vec![DepositLine {
                received_from: "Customer A".into(),
                from_account_id: "acct-sales".into(),
                from_account_name: "Sales".into(),
                memo: "Cash sale".into(),
                payment_method: "Cash".into(),
                check_ref: String::new(),
                amount: Money(50000),
            }],
            total: Money(50000),
        };
        post_deposit(4, &dep, "tester").unwrap().validate_balanced().unwrap();

        let adj = InventoryAdjustment {
            header: hdr("ia-1", TxnKind::InventoryAdjustment, "ADJ-1"),
            adjustment_account_id: "acct-cogs".into(),
            site_name: "Main Cooler".into(),
            item_id: "it-1".into(),
            item_name: "Cavendish".into(),
            qty_diff_millis: -2000,
            unit_cost: Money(2000),
            value_change: Money(-4000),
        };
        post_inventory_adjustment(5, &adj, "acct-inventory", "tester").unwrap().validate_balanced().unwrap();
    }
}
