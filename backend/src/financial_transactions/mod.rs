//! Modul transaksi finansial FIN-04: daftar/detail, pencatatan manual,
//! void/reversal, dan koreksi harga order dengan income pengganti.

pub mod dto;
pub mod service;

pub use dto::{
    CreateManualTransactionRequest, ListTransactionsParams, OrderFinancialCorrectionRequest,
    VoidTransactionRequest,
};
pub use service::FinancialTransactionService;
