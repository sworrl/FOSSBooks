use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SharedRecordKind {
    Customer,
    Invoice,
    SalesOrder,
    PurchaseOrder,
    Item,
}

impl SharedRecordKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Customer => "Customer",
            Self::Invoice => "Invoice",
            Self::SalesOrder => "Sales Order",
            Self::PurchaseOrder => "Purchase Order",
            Self::Item => "Item",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandoffStatus {
    Open,
    Claimed,
    Completed,
}

impl HandoffStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Open => "OPEN HANDOFF",
            Self::Claimed => "CLAIMED",
            Self::Completed => "DONE",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SharedRecordRef {
    pub kind: SharedRecordKind,
    pub record_id: String,
    pub ref_number: String,
    pub display_label: String,
    pub summary: String,
    pub status: HandoffStatus,
    pub claimed_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub channel: String,
    pub from_user: String,
    pub to_user: Option<String>,
    pub body: String,
    pub attachment: Option<SharedRecordRef>,
}
