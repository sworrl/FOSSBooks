pub const FOSSBOOKS_VERSION: &str = "27.001.011";
pub const FOSSBOOKS_BRAND: &str = brand::SUITE_NAME;

pub mod brand;
pub mod collab;
pub mod directory;
pub mod entities;
pub mod error;
pub mod ledger;
pub mod money;
pub mod paging;
pub mod reports;
pub mod starter;
pub mod startup;
pub mod uom;
pub mod writeback;

pub use brand::*;

pub use collab::*;
pub use directory::*;
pub use entities::*;
pub use error::CoreError;
pub use ledger::{GlLine, JournalPosting};
pub use money::Money;
pub use paging::{PageRequest, PageResponse, MAX_PAGE_SIZE};
pub use reports::*;
pub use starter::CompanyEdition;
pub use startup::*;
pub use uom::{UomFamily, UomUnit};
pub use writeback::*;
