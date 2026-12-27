//! Rute API v1 di router Axum (bertahap dari server sinkron legacy).

pub mod auth;
pub mod cookie;
pub mod cors;
pub mod extract;
pub mod orders;
pub mod stores;
pub mod users;

use axum::Router;
use axum::routing::{get, post};

use crate::api::AppState;

/// Router `/api/v1` untuk domain auth dan user management (AXUM-03).
pub fn api_v1_routes() -> Router<AppState> {
    Router::new()
        .route("/auth/register", post(auth::register))
        .route("/auth/login", post(auth::login))
        .route("/auth/me", get(auth::me))
        .route("/auth/logout", post(auth::logout))
        .route("/auth/refresh", post(auth::refresh))
        .route("/users", get(users::list).post(users::create))
        .route(
            "/users/{id}",
            get(users::detail)
                .patch(users::update)
                .delete(users::delete),
        )
        .route("/stores", post(stores::create))
        .route(
            "/stores/{storeId}",
            get(stores::detail).patch(stores::update),
        )
        .route(
            "/stores/{storeId}/orders",
            get(orders::list).post(orders::create),
        )
        .route(
            "/stores/{storeId}/orders/{orderId}",
            get(orders::detail).patch(orders::update),
        )
}
