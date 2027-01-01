//! Modul akun finansial FIN-05: daftar dan pembuatan akun toko.

pub mod dto;
pub mod service;

pub use dto::{AccountType, CreateFinancialAccountRequest, ListAccountsParams};
pub use service::FinancialAccountService;
