pub mod crypto;
pub mod error;
pub mod import_piparr;
pub mod import_qb;
pub mod masterkey;
pub mod qbw_native;
pub mod qbw_probe;
pub mod sa17_cipher;
pub mod store;
pub mod user_profile;

pub use crypto::DerivedKeys;
pub use error::UrdError;
pub use masterkey::{load_or_create_master_key, restrict_dir_to_admins, SEALED_FILE_NAME};
pub use qbw_native::{
    extract_qbw_dataset, inspect_qbw_read_only, verify_qbw_crc_integrity, verify_qbw_user_login,
    FastQbwStore, QbwAuditRecord, QbwExtractedDataset, QbwIsysUser, QbwLoginResult,
};
pub use qbw_probe::probe_qbw_file;
pub use sa17_cipher::{
    crc32_ieee, decode_qb_username, encode_qb_username, pack_sa17_password_blob,
    parse_sa17_slotted_rows, sa17_scramble, sa17_scramble_u32, unpack_sa17_password_blob,
    verify_raw_page_crc, verify_sa17_password, Sa17HeaderInfo, Sa17SlottedPage,
};
pub use store::{AuditEntry, BackupReport, ChainReport, CondenseReport, StoreMetrics, UrdStore};
pub use user_profile::{
    current_user_identity, load_current_user_recent_companies, load_recent_companies_from,
    remove_current_user_recent_company, remove_recent_company_in, save_current_user_recent_company,
    save_recent_company_in, seal_user_password, unseal_user_password, user_profile_dir_for,
    verify_windows_domain_logon,
};
