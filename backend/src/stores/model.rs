//! Model domain toko (tanpa ketergantungan HTTP/Axum).
//!
//! Representasi keanggotaan (`StoreMembership`) dan role toko (`StoreRole`)
//! berada di `crate::users::model` dan dipakai bersama oleh lapisan otorisasi.

use crate::users::StoreRole;

/// Data toko yang boleh dibaca oleh anggota toko.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    pub id: String,
    pub name: String,
    pub category_id: i16,
    pub created_at: String,
    pub updated_at: String,
}

/// Konteks toko yang sudah diverifikasi terhadap `store_members`.
///
/// Hanya dibangun oleh `StoreAuthorizationService` setelah repository
/// memvalidasi pasangan `user_id`/`store_id` di database; JWT hanya sumber
/// `user_id`, tidak pernah memuat `store_id` atau role toko.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreContext {
    pub user_id: String,
    pub store_id: String,
    pub role: StoreRole,
}

/// Data pesanan minimum untuk query berbatas `store_id` (fondasi AXUM-09).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreOrder {
    pub id: String,
    pub store_id: String,
    pub order_number: String,
    pub status: String,
    pub payment_status: String,
    pub total_amount: i64,
}
