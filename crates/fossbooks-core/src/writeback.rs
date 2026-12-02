use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum WriteMode {
    #[default]
    ReadOnlyVetting,
    UrdExclusive,
    UrdPrimaryWithQbOutbox,
}

impl WriteMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::ReadOnlyVetting => "READ-ONLY VETTING",
            Self::UrdExclusive => "URD EXCLUSIVE",
            Self::UrdPrimaryWithQbOutbox => "URD -> QB OUTBOX",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::ReadOnlyVetting => {
                "Read-Only Vetting: zero writes leave this PC or hit local URD/QB."
            }
            Self::UrdExclusive => {
                "URD Exclusive (Beta Mode 1): writes commit strictly to our encrypted Urðarbrunnr database; zero writes touch QuickBooks."
            }
            Self::UrdPrimaryWithQbOutbox => {
                "URD-First + QB Outbox (Beta Mode 2): commits to Urðarbrunnr first and queues records for selective Piparr/QB write-back."
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum QbWritebackStatus {
    #[default]
    Pending,
    Synced,
    Skipped,
    Failed,
}

impl QbWritebackStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Synced => "SYNCED TO QB",
            Self::Skipped => "SKIPPED",
            Self::Failed => "FAILED",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QbWritebackItem {
    pub id: String,
    pub created_at: DateTime<Utc>,
    pub entity_kind: String,
    pub ref_number: String,
    pub summary: String,
    pub payload_json: String,
    pub status: QbWritebackStatus,
    pub last_error: Option<String>,
    pub synced_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum OnboardingRequest {
    CreateFreshCompany {
        company_name: String,
        edition: String,
        data_dir: String,
    },
    ImportQuickBooksFile {
        file_path: String,
        company_name: String,
        data_dir: String,
    },
    ScanLocalQuickBooks,
}
