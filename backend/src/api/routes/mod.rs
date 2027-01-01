//! Rute API v1 di router Axum (bertahap dari server sinkron legacy).

pub mod auth;
pub mod cookie;
pub mod cors;
pub mod extract;
pub mod financial_accounts;
pub mod financial_categories;
pub mod financial_transactions;
pub mod fixed_expenses;
pub mod orders;
pub mod stores;
pub mod users;

use axum::Router;
use axum::routing::{get, patch, post};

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
        .route(
            "/stores/{storeId}/fixed-expense-templates",
            get(fixed_expenses::list_templates).post(fixed_expenses::create_template),
        )
        .route(
            "/stores/{storeId}/fixed-expense-templates/{templateId}",
            get(fixed_expenses::detail_template).patch(fixed_expenses::update_template),
        )
        .route(
            "/stores/{storeId}/fixed-expense-templates/{templateId}/activate",
            post(fixed_expenses::activate_template),
        )
        .route(
            "/stores/{storeId}/fixed-expense-templates/{templateId}/deactivate",
            post(fixed_expenses::deactivate_template),
        )
        .route(
            "/stores/{storeId}/fixed-expense-reminders",
            get(fixed_expenses::list_reminders),
        )
        .route(
            "/stores/{storeId}/fixed-expense-reminders/{reminderId}",
            get(fixed_expenses::detail_reminder),
        )
        .route(
            "/stores/{storeId}/fixed-expense-reminders/{reminderId}/confirm",
            post(fixed_expenses::confirm_reminder),
        )
        .route(
            "/stores/{storeId}/financial-accounts",
            get(financial_accounts::list).post(financial_accounts::create),
        )
        .route(
            "/stores/{storeId}/financial-categories",
            get(financial_categories::list).post(financial_categories::create),
        )
        .route(
            "/stores/{storeId}/financial-categories/{categoryId}",
            patch(financial_categories::rename),
        )
        .route(
            "/stores/{storeId}/financial-categories/{categoryId}/activate",
            post(financial_categories::activate),
        )
        .route(
            "/stores/{storeId}/financial-categories/{categoryId}/deactivate",
            post(financial_categories::deactivate),
        )
        .route(
            "/stores/{storeId}/financial-transactions",
            get(financial_transactions::list).post(financial_transactions::create_manual),
        )
        .route(
            "/stores/{storeId}/financial-transactions/{transactionId}",
            get(financial_transactions::detail),
        )
        .route(
            "/stores/{storeId}/financial-transactions/{transactionId}/void",
            post(financial_transactions::void),
        )
        .route(
            "/stores/{storeId}/orders/{orderId}/financial-correction",
            post(financial_transactions::correct_order),
        )
}
