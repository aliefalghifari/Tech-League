//! Service aplikasi order Axum (AXUM-10).
//!
//! Setiap operasi menjalankan verifikasi membership/role `store_members` dan
//! query/mutasi order di dalam transaksi PostgreSQL yang sama dengan urutan
//! lock `users` (`FOR SHARE`) → `store_members` (`FOR UPDATE`) → mutasi order.
//! Tidak ada cache membership/role; seluruh query order dibatasi `store_id`
//! oleh service domain sales yang sudah teruji.

use postgres::Transaction;
use serde_json::Value;

use crate::db::PgPool;
use crate::domain::DomainError;
use crate::domain::sales::service::{self as sales, NewOrder, UpdateOrder};
use crate::stores::{StoreAction, StoreAuthorizationService, StoreContext};
use crate::users::validation::is_uuid;

use super::dto::ListOrdersInput;

pub struct OrderService {
    pool: PgPool,
}

impl OrderService {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    pub async fn list(
        &self,
        user_id: &str,
        store_id: &str,
        query: ListOrdersInput,
    ) -> Result<Value, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ListOrders,
            )?;
            let body = sales::list_orders(
                &mut tx,
                &context.store_id,
                query.page,
                query.limit,
                query.offset,
                query.status.as_deref(),
                query.payment_status.as_deref(),
                query.search.as_deref(),
            )?;
            tx.commit().map_err(DomainError::from)?;
            Ok(body)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn create(
        &self,
        user_id: &str,
        store_id: &str,
        input: NewOrder,
    ) -> Result<Value, DomainError> {
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::CreateOrder,
            )?;
            let order = sales::create_order_in_tx(&mut tx, &context.store_id, input)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(order)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn detail(
        &self,
        user_id: &str,
        store_id: &str,
        order_id: &str,
    ) -> Result<Value, DomainError> {
        let order_id = validate_order_id(order_id)?;
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::ViewOrder,
            )?;
            let order = sales::order_detail(&mut tx, &context.store_id, &order_id)?
                .ok_or_else(|| DomainError::not_found("Pesanan tidak ditemukan."))?;
            tx.commit().map_err(DomainError::from)?;
            Ok(order)
        })
        .await
        .map_err(join_error)?
    }

    pub async fn update(
        &self,
        user_id: &str,
        store_id: &str,
        order_id: &str,
        input: UpdateOrder,
    ) -> Result<Value, DomainError> {
        let order_id = validate_order_id(order_id)?;
        let pool = self.pool.clone();
        let user_id = user_id.to_owned();
        let store_id = store_id.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut pooled = pool.acquire().map_err(DomainError::from)?;
            let client = pooled.client_mut().map_err(DomainError::from)?;
            let mut tx = client.transaction().map_err(DomainError::from)?;
            let context = StoreAuthorizationService::authorize_locked(
                &mut tx,
                &user_id,
                &store_id,
                StoreAction::UpdateOrder,
            )?;
            let order = update_order_in_authorized_tx(&mut tx, &context, &order_id, input)?;
            tx.commit().map_err(DomainError::from)?;
            Ok(order)
        })
        .await
        .map_err(join_error)?
    }
}

fn update_order_in_authorized_tx(
    tx: &mut Transaction<'_>,
    context: &StoreContext,
    order_id: &str,
    input: UpdateOrder,
) -> Result<Value, DomainError> {
    sales::update_order_in_tx(tx, &context.store_id, &context.user_id, order_id, input)
}

fn validate_order_id(raw: &str) -> Result<String, DomainError> {
    let candidate = raw.trim();
    if !is_uuid(candidate) {
        return Err(DomainError::validation_field(
            "orderId",
            "Format ID pesanan tidak valid.",
        ));
    }
    Ok(candidate.to_ascii_lowercase())
}

fn join_error(err: tokio::task::JoinError) -> DomainError {
    DomainError::internal(format!("tugas database order gagal: {err}"))
}
