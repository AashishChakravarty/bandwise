//! Shared engine for Bandwise: parsing system tool output, formatting, alert and budget rules, insights
//! and the SQLite store. No UI; the only I/O is the store's database file.

pub mod budgets;
pub mod core;
pub mod insights;
pub mod network;
pub mod records;
pub mod speed_test;
pub mod store;

pub use self::budgets::*;
pub use self::core::*;
pub use self::insights::*;
pub use self::network::*;
pub use self::records::*;
pub use self::speed_test::*;
pub use self::store::*;
