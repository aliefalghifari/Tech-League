//! Lapisan domain/use-case: logika bisnis dan state machine tanpa tipe HTTP.

pub mod catalog;
pub mod error;
pub mod finance;
pub mod fixed_expense;
pub mod inventory;
pub mod qc;
pub mod reporting;
pub mod repository;
pub mod sales;

pub use error::DomainError;
