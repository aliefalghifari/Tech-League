//! Lapisan otorisasi toko: validasi keanggotaan dan role toko per operasi.
//!
//! Platform role sengaja tidak ikut dihitung: administrator platform tidak
//! otomatis menjadi `owner` atau `staff` pada toko mana pun.
//!
//! AXUM-08/09: keputusan otorisasi dan operasi data toko dijalankan atomik oleh
//! repository; service memetakan hasil ke error domain, memegang matriks role,
//! dan membangun `StoreContext` hanya dari keanggotaan yang diverifikasi
//! database.

use postgres::Transaction;

use crate::domain::DomainError;
use crate::domain::repository::{row_bool, row_string};
use crate::users::model::{StoreMembership, StoreRole, User};
use crate::users::validation::is_uuid;

use super::model::{Store, StoreContext, StoreOrder};
use super::repository::{
    StoreAccessRepository, StoreOrderReadOutcome, StoreReadOutcome, StoreRepositoryError,
    StoreUpdateOutcome,
};

pub const MAX_STORE_NAME_CHARS: usize = 120;

const VIEW_STORE_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const MANAGE_STORE_ROLES: &[StoreRole] = &[StoreRole::Owner];
// Matriks MVP AXUM-10: operasi baca operasional boleh `owner` dan `staff`;
// mutasi pesanan (create/update) hanya `owner` karena menyentuh stok dan
// pencatatan finansial. Keputusan produk dapat melonggarkan `staff` bila perlu.
const LIST_ORDER_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const CREATE_ORDER_ROLES: &[StoreRole] = &[StoreRole::Owner];
const VIEW_ORDER_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const UPDATE_ORDER_ROLES: &[StoreRole] = &[StoreRole::Owner];
// FIN-03A: seluruh operasi fixed expense (template dan reminder) boleh
// dilakukan owner maupun staff sesuai keputusan produk.
const FIN03_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
// FIN-04: baca/input manual boleh owner+staff; void/reversal dan koreksi order owner-only.
const VIEW_FINANCIAL_TRANSACTIONS_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const RECORD_MANUAL_FINANCIAL_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const VOID_FINANCIAL_TRANSACTION_ROLES: &[StoreRole] = &[StoreRole::Owner];
const CORRECT_ORDER_FINANCIALS_ROLES: &[StoreRole] = &[StoreRole::Owner];
// FIN-05: daftar akun boleh owner+staff; pembuatan akun hanya owner.
const VIEW_FINANCIAL_ACCOUNTS_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const CREATE_FINANCIAL_ACCOUNT_ROLES: &[StoreRole] = &[StoreRole::Owner];
// FIN-07: baca kategori boleh owner+staff; create/rename/status hanya owner.
const VIEW_FINANCIAL_CATEGORIES_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const MANAGE_FINANCIAL_CATEGORIES_ROLES: &[StoreRole] = &[StoreRole::Owner];

/// Operasi toko yang membutuhkan pemeriksaan role toko.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreAction {
    /// Membaca data toko: diizinkan untuk `owner` dan `staff`.
    ViewStore,
    /// Mengubah data toko: hanya `owner`.
    ManageStore,
    /// Menampilkan daftar pesanan toko: diizinkan untuk `owner` dan `staff`.
    ListOrders,
    /// Membuat pesanan baru: hanya `owner`.
    CreateOrder,
    /// Membaca detail pesanan toko: diizinkan untuk `owner` dan `staff`.
    ViewOrder,
    /// Mengubah status/pembayaran/catatan pesanan: hanya `owner`.
    UpdateOrder,
    /// Melihat daftar/detail template pengeluaran tetap: `owner` dan `staff`.
    ViewFixedExpenseTemplates,
    /// Mengelola template pengeluaran tetap: `owner` dan `staff`.
    ManageFixedExpenseTemplates,
    /// Melihat daftar/detail reminder pengeluaran tetap: `owner` dan `staff`.
    ViewFixedExpenseReminders,
    /// Mengonfirmasi pembayaran reminder pengeluaran tetap: `owner` dan `staff`.
    ConfirmFixedExpenseReminder,
    /// Melihat daftar/detail transaksi finansial: `owner` dan `staff`.
    ViewFinancialTransactions,
    /// Mencatat income manual atau expense variable: `owner` dan `staff`.
    RecordManualFinancialTransaction,
    /// Void transaksi dan reversal cash movement: hanya `owner`.
    VoidFinancialTransaction,
    /// Koreksi harga order beserta income pengganti: hanya `owner`.
    CorrectOrderFinancials,
    /// Melihat daftar akun finansial toko: `owner` dan `staff`.
    ViewFinancialAccounts,
    /// Membuat akun finansial baru: hanya `owner`.
    CreateFinancialAccount,
    /// Melihat daftar kategori finansial toko: `owner` dan `staff`.
    ViewFinancialCategories,
    /// Membuat/mengubah/mengaktifkan/menonaktifkan kategori finansial: hanya `owner`.
    ManageFinancialCategories,
}

/// Daftar role yang diizinkan untuk sebuah operasi toko.
pub fn allowed_roles(action: StoreAction) -> &'static [StoreRole] {
    match action {
        StoreAction::ViewStore => VIEW_STORE_ROLES,
        StoreAction::ManageStore => MANAGE_STORE_ROLES,
        StoreAction::ListOrders => LIST_ORDER_ROLES,
        StoreAction::CreateOrder => CREATE_ORDER_ROLES,
        StoreAction::ViewOrder => VIEW_ORDER_ROLES,
        StoreAction::UpdateOrder => UPDATE_ORDER_ROLES,
        StoreAction::ViewFixedExpenseTemplates
        | StoreAction::ManageFixedExpenseTemplates
        | StoreAction::ViewFixedExpenseReminders
        | StoreAction::ConfirmFixedExpenseReminder => FIN03_ROLES,
        StoreAction::ViewFinancialTransactions => VIEW_FINANCIAL_TRANSACTIONS_ROLES,
        StoreAction::RecordManualFinancialTransaction => RECORD_MANUAL_FINANCIAL_ROLES,
        StoreAction::VoidFinancialTransaction => VOID_FINANCIAL_TRANSACTION_ROLES,
        StoreAction::CorrectOrderFinancials => CORRECT_ORDER_FINANCIALS_ROLES,
        StoreAction::ViewFinancialAccounts => VIEW_FINANCIAL_ACCOUNTS_ROLES,
        StoreAction::CreateFinancialAccount => CREATE_FINANCIAL_ACCOUNT_ROLES,
        StoreAction::ViewFinancialCategories => VIEW_FINANCIAL_CATEGORIES_ROLES,
        StoreAction::ManageFinancialCategories => MANAGE_FINANCIAL_CATEGORIES_ROLES,
    }
}

/// Matriks izin role toko yang eksplisit.
pub fn role_allows(role: StoreRole, action: StoreAction) -> bool {
    allowed_roles(action).contains(&role)
}

fn map_repository_error(err: StoreRepositoryError) -> DomainError {
    match err {
        StoreRepositoryError::Backend(detail) => DomainError::internal(detail),
    }
}

fn ensure_active(user: &User) -> Result<(), DomainError> {
    if !user.is_active {
        return Err(DomainError::unauthenticated(
            "Token tidak valid atau sudah berakhir.",
        ));
    }
    Ok(())
}

fn validate_store_id(store_id: &str) -> Result<&str, DomainError> {
    let candidate = store_id.trim();
    if !is_uuid(candidate) {
        return Err(DomainError::validation_field(
            "storeId",
            "Format ID toko tidak valid.",
        ));
    }
    Ok(candidate)
}

fn validate_order_id(order_id: &str) -> Result<&str, DomainError> {
    let candidate = order_id.trim();
    if !is_uuid(candidate) {
        return Err(DomainError::validation_field(
            "orderId",
            "Format ID pesanan tidak valid.",
        ));
    }
    Ok(candidate)
}

fn inactive_user_error() -> DomainError {
    DomainError::unauthenticated("Token tidak valid atau sudah berakhir.")
}

fn store_not_found_error() -> DomainError {
    DomainError::not_found("Toko tidak ditemukan.")
}

fn order_not_found_error() -> DomainError {
    DomainError::not_found("Pesanan tidak ditemukan.")
}

fn role_denied_error() -> DomainError {
    DomainError::forbidden("Role toko Anda tidak mengizinkan operasi ini.")
}

fn verified_context(user_id: &str, store_id: &str, membership: &StoreMembership) -> StoreContext {
    StoreContext {
        user_id: user_id.to_owned(),
        store_id: store_id.to_owned(),
        role: membership.role,
    }
}

/// Service otorisasi toko yang independen dari Axum.
///
/// Setiap pemanggilan membaca ulang keanggotaan dari repository (tanpa cache);
/// role toko selalu berasal dari `store_members`, bukan JWT/body/query.
pub struct StoreAuthorizationService<'a> {
    repository: &'a dyn StoreAccessRepository,
}

impl<'a> StoreAuthorizationService<'a> {
    pub fn new(repository: &'a dyn StoreAccessRepository) -> Self {
        Self { repository }
    }

    /// Verifikasi keanggotaan dan permission untuk operasi toko.
    ///
    /// Untuk mutasi sensitif gunakan [`Self::update_store`] atau
    /// [`Self::update_store_authorized`] agar pemeriksaan dan mutasi berada
    /// dalam transaksi database yang sama.
    pub async fn authorize(
        &self,
        user: &User,
        store_id: &str,
        action: StoreAction,
    ) -> Result<StoreContext, DomainError> {
        let (context, _store) = self.read_store_for_action(user, store_id, action).await?;
        Ok(context)
    }

    /// Baca toko dan bangun `StoreContext` dari snapshot database yang sama.
    pub async fn get_store(
        &self,
        user: &User,
        store_id: &str,
    ) -> Result<(StoreContext, Store), DomainError> {
        self.read_store_for_action(user, store_id, StoreAction::ViewStore)
            .await
    }

    async fn read_store_for_action(
        &self,
        user: &User,
        store_id: &str,
        action: StoreAction,
    ) -> Result<(StoreContext, Store), DomainError> {
        ensure_active(user)?;
        let store_id = validate_store_id(store_id)?;
        let outcome = self
            .repository
            .get_store_for_member(&user.id, store_id)
            .await
            .map_err(map_repository_error)?;
        match outcome {
            StoreReadOutcome::Found { store, membership } => {
                if !role_allows(membership.role, action) {
                    return Err(role_denied_error());
                }
                Ok((verified_context(&user.id, store_id, &membership), *store))
            }
            // Non-member dan toko yang tidak ada sama-sama 404 agar keberadaan
            // toko tidak dapat dienumerasi.
            StoreReadOutcome::NotMember | StoreReadOutcome::StoreMissing => {
                Err(store_not_found_error())
            }
            StoreReadOutcome::InactiveUser => Err(inactive_user_error()),
        }
    }

    /// Normalisasi dan validasi nama toko sesuai constraint `stores.name`.
    pub fn normalize_store_name(raw: &str) -> Result<String, DomainError> {
        normalize_store_name(raw)
    }

    /// Ubah nama toko dengan validasi keanggotaan/role di transaksi repository.
    pub async fn update_store(
        &self,
        user: &User,
        store_id: &str,
        raw_name: &str,
    ) -> Result<(StoreContext, Store), DomainError> {
        ensure_active(user)?;
        let store_id = validate_store_id(store_id)?;
        self.update_store_for_identity(&user.id, store_id, raw_name)
            .await
    }

    /// Ubah nama toko memakai `StoreContext` yang sudah diverifikasi extractor;
    /// repository tetap memeriksa ulang keanggotaan/role di transaksi yang sama
    /// dengan UPDATE sehingga context lama tidak dapat melewati pencabutan.
    pub async fn update_store_authorized(
        &self,
        context: &StoreContext,
        raw_name: &str,
    ) -> Result<Store, DomainError> {
        let store_id = validate_store_id(&context.store_id)?;
        let (_context, store) = self
            .update_store_for_identity(&context.user_id, store_id, raw_name)
            .await?;
        Ok(store)
    }

    async fn update_store_for_identity(
        &self,
        user_id: &str,
        store_id: &str,
        raw_name: &str,
    ) -> Result<(StoreContext, Store), DomainError> {
        let name = normalize_store_name(raw_name)?;
        let outcome = self
            .repository
            .update_store_name_for_roles(
                user_id,
                store_id,
                &name,
                allowed_roles(StoreAction::ManageStore),
            )
            .await
            .map_err(map_repository_error)?;
        match outcome {
            StoreUpdateOutcome::Updated { store, membership } => {
                if !role_allows(membership.role, StoreAction::ManageStore) {
                    return Err(role_denied_error());
                }
                Ok((verified_context(user_id, store_id, &membership), *store))
            }
            StoreUpdateOutcome::RoleDenied => Err(role_denied_error()),
            StoreUpdateOutcome::NotMember | StoreUpdateOutcome::StoreMissing => {
                Err(store_not_found_error())
            }
            StoreUpdateOutcome::InactiveUser => Err(inactive_user_error()),
        }
    }

    /// Verifikasi keanggotaan/role di dalam transaksi pemanggil dengan urutan
    /// lock `users` (`FOR SHARE`) → `store_members` (`FOR UPDATE`).
    ///
    /// Dipakai operasi order AXUM-10 agar authorization dan mutasi/query order
    /// berada dalam transaksi yang sama; tidak ada cache membership/role.
    pub fn authorize_locked(
        tx: &mut Transaction<'_>,
        user_id: &str,
        store_id: &str,
        action: StoreAction,
    ) -> Result<StoreContext, DomainError> {
        let store_id = validate_store_id(store_id)?;
        if !is_uuid(user_id) {
            return Err(inactive_user_error());
        }
        let user_row = tx
            .query_opt(
                "SELECT is_active FROM users WHERE id = $1::text::uuid FOR SHARE",
                &[&user_id],
            )
            .map_err(DomainError::from)?;
        let Some(user_row) = user_row else {
            return Err(inactive_user_error());
        };
        if !row_bool(&user_row, "is_active")? {
            return Err(inactive_user_error());
        }

        let membership_row = tx
            .query_opt(
                "SELECT role
                 FROM store_members
                 WHERE user_id = $1::text::uuid AND store_id = $2::text::uuid
                 FOR UPDATE",
                &[&user_id, &store_id],
            )
            .map_err(DomainError::from)?;
        let Some(membership_row) = membership_row else {
            // Non-member dan toko yang tidak ada sama-sama 404 (anti-enumerasi).
            return Err(store_not_found_error());
        };
        let raw_role = row_string(&membership_row, "role")?;
        let role = StoreRole::parse(&raw_role)
            .ok_or_else(|| DomainError::internal("role keanggotaan toko tidak valid"))?;
        if !role_allows(role, action) {
            return Err(role_denied_error());
        }
        Ok(StoreContext {
            user_id: user_id.to_owned(),
            store_id: store_id.to_owned(),
            role,
        })
    }

    /// Baca pesanan dengan batas `store_id`; pesanan toko lain/tidak ada → 404.
    pub async fn get_order(
        &self,
        user: &User,
        store_id: &str,
        order_id: &str,
    ) -> Result<(StoreContext, StoreOrder), DomainError> {
        ensure_active(user)?;
        let store_id = validate_store_id(store_id)?;
        let order_id = validate_order_id(order_id)?;
        let outcome = self
            .repository
            .get_order_for_member(&user.id, store_id, order_id)
            .await
            .map_err(map_repository_error)?;
        match outcome {
            StoreOrderReadOutcome::Found { order, membership } => {
                if !role_allows(membership.role, StoreAction::ViewOrder) {
                    return Err(role_denied_error());
                }
                Ok((verified_context(&user.id, store_id, &membership), *order))
            }
            StoreOrderReadOutcome::NotMember | StoreOrderReadOutcome::OrderMissing => {
                Err(order_not_found_error())
            }
            StoreOrderReadOutcome::InactiveUser => Err(inactive_user_error()),
        }
    }
}

/// Ambil data toko untuk anggota toko (`owner`/`staff`) secara atomik.
pub async fn get_store(
    repository: &dyn StoreAccessRepository,
    user: &User,
    store_id: &str,
) -> Result<(Store, StoreContext), DomainError> {
    let service = StoreAuthorizationService::new(repository);
    let (context, store) = service.get_store(user, store_id).await?;
    Ok((store, context))
}

/// Normalisasi dan validasi nama toko sesuai constraint `stores.name`.
pub fn normalize_store_name(raw: &str) -> Result<String, DomainError> {
    let name = raw.trim();
    let length = name.chars().count();
    if length == 0 {
        return Err(DomainError::validation_field(
            "name",
            "Nama toko wajib diisi.",
        ));
    }
    if length > MAX_STORE_NAME_CHARS {
        return Err(DomainError::validation_field(
            "name",
            format!("Nama toko maksimal {MAX_STORE_NAME_CHARS} karakter."),
        ));
    }
    Ok(name.to_owned())
}

/// Ubah nama toko; hanya `owner` toko bersangkutan yang diizinkan. Lock dan
/// UPDATE dijalankan atomik oleh repository agar revocation/role change
/// konkuren tidak dapat disusupi mutasi.
pub async fn update_store(
    repository: &dyn StoreAccessRepository,
    user: &User,
    store_id: &str,
    raw_name: &str,
) -> Result<Store, DomainError> {
    let service = StoreAuthorizationService::new(repository);
    let (_context, store) = service.update_store(user, store_id, raw_name).await?;
    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::repository::{
        InMemoryStoreAccessRepository, in_memory_membership, in_memory_order, in_memory_store,
    };
    use crate::users::PlatformRole;

    const USER_ID: &str = "00000000-0000-4000-8000-000000000001";
    const OTHER_USER_ID: &str = "00000000-0000-4000-8000-000000000002";
    const STORE_ID: &str = "00000000-0000-4000-8000-000000000010";
    const OTHER_STORE_ID: &str = "00000000-0000-4000-8000-000000000020";
    const ORDER_ID: &str = "00000000-0000-4000-8000-000000000100";
    const OTHER_ORDER_ID: &str = "00000000-0000-4000-8000-000000000200";

    fn user(id: &str, active: bool) -> User {
        User {
            id: id.to_owned(),
            full_name: "Pengguna Uji".to_owned(),
            email: format!("{id}@example.com"),
            password_hash: "hash".to_owned(),
            platform_role: PlatformRole::User,
            is_active: active,
            timezone: "Asia/Jakarta".to_owned(),
            created_at: "2026-01-01T00:00:00Z".to_owned(),
            updated_at: "2026-01-01T00:00:00Z".to_owned(),
        }
    }

    fn repo_with(role: StoreRole) -> InMemoryStoreAccessRepository {
        let repo = InMemoryStoreAccessRepository::new();
        repo.insert_store(in_memory_store(STORE_ID, "Toko Awal"));
        repo.insert_membership(in_memory_membership(USER_ID, STORE_ID, role));
        repo
    }

    #[test]
    fn role_matrix_separates_owner_and_staff() {
        assert!(role_allows(StoreRole::Owner, StoreAction::ViewStore));
        assert!(role_allows(StoreRole::Owner, StoreAction::ManageStore));
        assert!(role_allows(StoreRole::Owner, StoreAction::ListOrders));
        assert!(role_allows(StoreRole::Owner, StoreAction::CreateOrder));
        assert!(role_allows(StoreRole::Owner, StoreAction::ViewOrder));
        assert!(role_allows(StoreRole::Owner, StoreAction::UpdateOrder));
        assert!(role_allows(StoreRole::Staff, StoreAction::ViewStore));
        assert!(!role_allows(StoreRole::Staff, StoreAction::ManageStore));
        assert!(role_allows(StoreRole::Staff, StoreAction::ListOrders));
        assert!(!role_allows(StoreRole::Staff, StoreAction::CreateOrder));
        assert!(role_allows(StoreRole::Staff, StoreAction::ViewOrder));
        assert!(!role_allows(StoreRole::Staff, StoreAction::UpdateOrder));
        for action in [
            StoreAction::ViewFixedExpenseTemplates,
            StoreAction::ManageFixedExpenseTemplates,
            StoreAction::ViewFixedExpenseReminders,
            StoreAction::ConfirmFixedExpenseReminder,
        ] {
            assert!(role_allows(StoreRole::Owner, action));
            assert!(role_allows(StoreRole::Staff, action));
        }
        for action in [
            StoreAction::ViewFinancialTransactions,
            StoreAction::RecordManualFinancialTransaction,
        ] {
            assert!(role_allows(StoreRole::Owner, action));
            assert!(role_allows(StoreRole::Staff, action));
        }
        for action in [
            StoreAction::VoidFinancialTransaction,
            StoreAction::CorrectOrderFinancials,
        ] {
            assert!(role_allows(StoreRole::Owner, action));
            assert!(!role_allows(StoreRole::Staff, action));
        }
        assert!(role_allows(
            StoreRole::Owner,
            StoreAction::ViewFinancialAccounts
        ));
        assert!(role_allows(
            StoreRole::Staff,
            StoreAction::ViewFinancialAccounts
        ));
        assert!(role_allows(
            StoreRole::Owner,
            StoreAction::CreateFinancialAccount
        ));
        assert!(!role_allows(
            StoreRole::Staff,
            StoreAction::CreateFinancialAccount
        ));
        assert!(role_allows(
            StoreRole::Owner,
            StoreAction::ViewFinancialCategories
        ));
        assert!(role_allows(
            StoreRole::Staff,
            StoreAction::ViewFinancialCategories
        ));
        assert!(role_allows(
            StoreRole::Owner,
            StoreAction::ManageFinancialCategories
        ));
        assert!(!role_allows(
            StoreRole::Staff,
            StoreAction::ManageFinancialCategories
        ));
        for action in [
            StoreAction::ViewStore,
            StoreAction::ManageStore,
            StoreAction::ListOrders,
            StoreAction::CreateOrder,
            StoreAction::ViewOrder,
            StoreAction::UpdateOrder,
            StoreAction::ViewFixedExpenseTemplates,
            StoreAction::ManageFixedExpenseTemplates,
            StoreAction::ViewFixedExpenseReminders,
            StoreAction::ConfirmFixedExpenseReminder,
            StoreAction::ViewFinancialTransactions,
            StoreAction::RecordManualFinancialTransaction,
            StoreAction::VoidFinancialTransaction,
            StoreAction::CorrectOrderFinancials,
            StoreAction::ViewFinancialAccounts,
            StoreAction::CreateFinancialAccount,
            StoreAction::ViewFinancialCategories,
            StoreAction::ManageFinancialCategories,
        ] {
            for role in [StoreRole::Owner, StoreRole::Staff] {
                assert_eq!(
                    role_allows(role, action),
                    allowed_roles(action).contains(&role)
                );
            }
        }
    }

    #[test]
    fn store_name_is_trimmed_and_limited() {
        assert_eq!(
            normalize_store_name("  Toko Baru  ").expect("nama valid"),
            "Toko Baru"
        );
        assert!(normalize_store_name("   ").is_err());
        assert!(normalize_store_name(&"a".repeat(MAX_STORE_NAME_CHARS)).is_ok());
        assert!(normalize_store_name(&"a".repeat(MAX_STORE_NAME_CHARS + 1)).is_err());
    }

    #[tokio::test]
    async fn read_and_update_enforce_membership_and_roles() {
        let owner_repo = repo_with(StoreRole::Owner);
        let service = StoreAuthorizationService::new(&owner_repo);
        let (context, store) = service
            .get_store(&user(USER_ID, true), STORE_ID)
            .await
            .expect("owner boleh membaca");
        assert_eq!(store.name, "Toko Awal");
        assert_eq!(context.user_id, USER_ID);
        assert_eq!(context.store_id, STORE_ID);
        assert_eq!(context.role, StoreRole::Owner);
        let authorized = service
            .authorize(&user(USER_ID, true), STORE_ID, StoreAction::ManageStore)
            .await
            .expect("owner boleh manage");
        assert_eq!(authorized, context);

        let (context, updated) = service
            .update_store(&user(USER_ID, true), STORE_ID, "  Toko Baru ")
            .await
            .expect("owner boleh mengubah");
        assert_eq!(updated.name, "Toko Baru");
        assert_eq!(context.role, StoreRole::Owner);

        let staff_repo = repo_with(StoreRole::Staff);
        let staff_service = StoreAuthorizationService::new(&staff_repo);
        let (staff_context, _) = staff_service
            .get_store(&user(USER_ID, true), STORE_ID)
            .await
            .expect("staff boleh membaca");
        assert_eq!(staff_context.role, StoreRole::Staff);
        let err = staff_service
            .authorize(&user(USER_ID, true), STORE_ID, StoreAction::ManageStore)
            .await
            .expect_err("staff tidak boleh manage");
        assert!(matches!(err, DomainError::Forbidden(_)));
        let err = staff_service
            .update_store(&user(USER_ID, true), STORE_ID, "Tidak Boleh")
            .await
            .expect_err("staff tidak boleh manage");
        assert!(matches!(err, DomainError::Forbidden(_)));
        let (_, store) = staff_service
            .get_store(&user(USER_ID, true), STORE_ID)
            .await
            .expect("baca ulang");
        assert_eq!(store.name, "Toko Awal");

        for err in [
            service
                .get_store(&user(OTHER_USER_ID, true), STORE_ID)
                .await
                .expect_err("bukan anggota"),
            service
                .update_store(&user(OTHER_USER_ID, true), STORE_ID, "Tidak Boleh")
                .await
                .expect_err("bukan anggota"),
            service
                .get_store(&user(USER_ID, true), OTHER_STORE_ID)
                .await
                .expect_err("toko lain"),
        ] {
            assert!(matches!(err, DomainError::NotFound(_)));
        }

        let err = service
            .get_store(&user(USER_ID, false), STORE_ID)
            .await
            .expect_err("user nonaktif");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
        let err = service
            .update_store(&user(USER_ID, false), STORE_ID, "Tidak Boleh")
            .await
            .expect_err("user nonaktif");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
    }

    #[tokio::test]
    async fn inactive_user_in_repository_is_rejected_atomically() {
        let repo = repo_with(StoreRole::Owner);
        let service = StoreAuthorizationService::new(&repo);
        repo.set_user_inactive(USER_ID);
        let err = service
            .update_store(&user(USER_ID, true), STORE_ID, "Tidak Boleh")
            .await
            .expect_err("user nonaktif di repository");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
        let err = service
            .get_store(&user(USER_ID, true), STORE_ID)
            .await
            .expect_err("user nonaktif di repository");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
    }

    #[tokio::test]
    async fn rejects_invalid_store_id_with_validation_error() {
        let repo = InMemoryStoreAccessRepository::new();
        let service = StoreAuthorizationService::new(&repo);
        let err = service
            .get_store(&user(USER_ID, true), "bukan-uuid")
            .await
            .expect_err("uuid invalid");
        assert!(matches!(err, DomainError::Validation { .. }));
        let err = service
            .update_store(&user(USER_ID, true), "bukan-uuid", "Nama")
            .await
            .expect_err("uuid invalid");
        assert!(matches!(err, DomainError::Validation { .. }));
    }

    #[tokio::test]
    async fn order_query_is_scoped_to_store_and_membership() {
        let repo = repo_with(StoreRole::Owner);
        repo.insert_store(in_memory_store(OTHER_STORE_ID, "Toko Lain"));
        repo.insert_order(in_memory_order(ORDER_ID, STORE_ID));
        repo.insert_order(in_memory_order(OTHER_ORDER_ID, OTHER_STORE_ID));
        let service = StoreAuthorizationService::new(&repo);
        let owner = user(USER_ID, true);

        let (context, order) = service
            .get_order(&owner, STORE_ID, ORDER_ID)
            .await
            .expect("owner boleh membaca pesanan tokonya");
        assert_eq!(context.store_id, STORE_ID);
        assert_eq!(order.id, ORDER_ID);
        assert_eq!(order.store_id, STORE_ID);

        // Pesanan toko lain dan pesanan yang tidak ada sama-sama 404.
        let cross_store = service
            .get_order(&owner, STORE_ID, OTHER_ORDER_ID)
            .await
            .expect_err("pesanan toko lain");
        assert!(matches!(cross_store, DomainError::NotFound(_)));
        let missing = service
            .get_order(&owner, STORE_ID, "00000000-0000-4000-8000-000000000999")
            .await
            .expect_err("pesanan tidak ada");
        assert!(matches!(missing, DomainError::NotFound(_)));

        let outsider = service
            .get_order(&user(OTHER_USER_ID, true), STORE_ID, ORDER_ID)
            .await
            .expect_err("bukan anggota");
        assert!(matches!(outsider, DomainError::NotFound(_)));

        let invalid = service
            .get_order(&owner, STORE_ID, "bukan-uuid")
            .await
            .expect_err("orderId invalid");
        assert!(matches!(invalid, DomainError::Validation { .. }));

        let staff_repo = repo_with(StoreRole::Staff);
        staff_repo.insert_order(in_memory_order(ORDER_ID, STORE_ID));
        let staff_service = StoreAuthorizationService::new(&staff_repo);
        let (context, _) = staff_service
            .get_order(&user(USER_ID, true), STORE_ID, ORDER_ID)
            .await
            .expect("staff boleh membaca pesanan");
        assert_eq!(context.role, StoreRole::Staff);
    }
}
