//! Library backend TechLeague (native Rust, std-first).

#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod config;
pub mod db;
pub mod domain;
pub mod env;
pub mod financial_accounts;
pub mod financial_categories;
pub mod financial_transactions;
pub mod fixed_expenses;
pub mod logging;
pub mod orders;
pub mod stores;
pub mod users;
