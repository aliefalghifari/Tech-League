//! Lapisan otorisasi toko: validasi keanggotaan dan role toko per operasi.
//!
//! Platform role sengaja tidak ikut dihitung: administrator platform tidak
//! otomatis menjadi `owner` atau `staff` pada toko mana pun.
//!
//! AXUM-08: keputusan otorisasi dan operasi data toko dijalankan atomik oleh
//! repository; service hanya memetakan hasil ke error domain dan memegang
//! matriks role.

use crate::domain::DomainError;
use crate::users::model::{StoreMembership, StoreRole, User};
use crate::users::validation::is_uuid;

use super::model::Store;
use super::repository::{
    StoreAccessRepository, StoreReadOutcome, StoreRepositoryError, StoreUpdateOutcome,
};

pub const MAX_STORE_NAME_CHARS: usize = 120;

const VIEW_STORE_ROLES: &[StoreRole] = &[StoreRole::Owner, StoreRole::Staff];
const MANAGE_STORE_ROLES: &[StoreRole] = &[StoreRole::Owner];

/// Operasi toko yang membutuhkan pemeriksaan role toko.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreAction {
    /// Membaca data toko: diizinkan untuk `owner` dan `staff`.
    ViewStore,
    /// Mengubah data toko: hanya `owner`.
    ManageStore,
}

/// Daftar role yang diizinkan untuk sebuah operasi toko.
pub fn allowed_roles(action: StoreAction) -> &'static [StoreRole] {
    match action {
        StoreAction::ViewStore => VIEW_STORE_ROLES,
        StoreAction::ManageStore => MANAGE_STORE_ROLES,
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

fn inactive_user_error() -> DomainError {
    DomainError::unauthenticated("Token tidak valid atau sudah berakhir.")
}

fn not_member_error() -> DomainError {
    DomainError::forbidden("Anda bukan anggota toko ini.")
}

fn role_denied_error() -> DomainError {
    DomainError::forbidden("Role toko Anda tidak mengizinkan operasi ini.")
}

/// Ambil data toko untuk anggota toko (`owner`/`staff`) secara atomik.
pub async fn get_store(
    repository: &dyn StoreAccessRepository,
    user: &User,
    store_id: &str,
) -> Result<(Store, StoreMembership), DomainError> {
    ensure_active(user)?;
    let store_id = validate_store_id(store_id)?;
    let outcome = repository
        .get_store_for_member(&user.id, store_id)
        .await
        .map_err(map_repository_error)?;
    match outcome {
        StoreReadOutcome::Found { store, membership } => {
            if !role_allows(membership.role, StoreAction::ViewStore) {
                return Err(role_denied_error());
            }
            Ok((*store, *membership))
        }
        StoreReadOutcome::NotMember => Err(not_member_error()),
        StoreReadOutcome::InactiveUser => Err(inactive_user_error()),
        StoreReadOutcome::StoreMissing => Err(DomainError::not_found("Toko tidak ditemukan.")),
    }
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
    ensure_active(user)?;
    let store_id = validate_store_id(store_id)?;
    let name = normalize_store_name(raw_name)?;
    let outcome = repository
        .update_store_name_for_roles(
            &user.id,
            store_id,
            &name,
            allowed_roles(StoreAction::ManageStore),
        )
        .await
        .map_err(map_repository_error)?;
    match outcome {
        StoreUpdateOutcome::Updated(store) => Ok(store),
        StoreUpdateOutcome::RoleDenied => Err(role_denied_error()),
        StoreUpdateOutcome::NotMember => Err(not_member_error()),
        StoreUpdateOutcome::InactiveUser => Err(inactive_user_error()),
        StoreUpdateOutcome::StoreMissing => Err(DomainError::not_found("Toko tidak ditemukan.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::repository::{
        InMemoryStoreAccessRepository, in_memory_membership, in_memory_store,
    };
    use crate::users::PlatformRole;

    const USER_ID: &str = "00000000-0000-4000-8000-000000000001";
    const OTHER_USER_ID: &str = "00000000-0000-4000-8000-000000000002";
    const STORE_ID: &str = "00000000-0000-4000-8000-000000000010";

    fn user(id: &str, active: bool) -> User {
        User {
            id: id.to_owned(),
            full_name: "Pengguna Uji".to_owned(),
            email: format!("{id}@example.com"),
            password_hash: "hash".to_owned(),
            platform_role: PlatformRole::User,
            is_active: active,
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
        assert!(role_allows(StoreRole::Staff, StoreAction::ViewStore));
        assert!(!role_allows(StoreRole::Staff, StoreAction::ManageStore));
        for action in [StoreAction::ViewStore, StoreAction::ManageStore] {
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
        let (store, membership) = get_store(&owner_repo, &user(USER_ID, true), STORE_ID)
            .await
            .expect("owner boleh membaca");
        assert_eq!(store.name, "Toko Awal");
        assert_eq!(membership.role, StoreRole::Owner);

        let updated = update_store(&owner_repo, &user(USER_ID, true), STORE_ID, "  Toko Baru ")
            .await
            .expect("owner boleh mengubah");
        assert_eq!(updated.name, "Toko Baru");

        let staff_repo = repo_with(StoreRole::Staff);
        assert!(
            get_store(&staff_repo, &user(USER_ID, true), STORE_ID)
                .await
                .is_ok()
        );
        let err = update_store(&staff_repo, &user(USER_ID, true), STORE_ID, "Tidak Boleh")
            .await
            .expect_err("staff tidak boleh manage");
        assert!(matches!(err, DomainError::Forbidden(_)));
        let (store, _) = get_store(&staff_repo, &user(USER_ID, true), STORE_ID)
            .await
            .expect("baca ulang");
        assert_eq!(store.name, "Toko Awal");

        let err = get_store(&owner_repo, &user(OTHER_USER_ID, true), STORE_ID)
            .await
            .expect_err("bukan anggota");
        assert!(matches!(err, DomainError::Forbidden(_)));
        let err = update_store(
            &owner_repo,
            &user(OTHER_USER_ID, true),
            STORE_ID,
            "Tidak Boleh",
        )
        .await
        .expect_err("bukan anggota");
        assert!(matches!(err, DomainError::Forbidden(_)));

        let err = get_store(&owner_repo, &user(USER_ID, false), STORE_ID)
            .await
            .expect_err("user nonaktif");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
        let err = update_store(&owner_repo, &user(USER_ID, false), STORE_ID, "Tidak Boleh")
            .await
            .expect_err("user nonaktif");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
    }

    #[tokio::test]
    async fn inactive_user_in_repository_is_rejected_atomically() {
        let repo = repo_with(StoreRole::Owner);
        repo.set_user_inactive(USER_ID);
        let err = update_store(&repo, &user(USER_ID, true), STORE_ID, "Tidak Boleh")
            .await
            .expect_err("user nonaktif di repository");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
        let err = get_store(&repo, &user(USER_ID, true), STORE_ID)
            .await
            .expect_err("user nonaktif di repository");
        assert!(matches!(err, DomainError::Unauthenticated(_)));
    }

    #[tokio::test]
    async fn rejects_invalid_store_id_with_validation_error() {
        let repo = InMemoryStoreAccessRepository::new();
        let err = get_store(&repo, &user(USER_ID, true), "bukan-uuid")
            .await
            .expect_err("uuid invalid");
        assert!(matches!(err, DomainError::Validation { .. }));
        let err = update_store(&repo, &user(USER_ID, true), "bukan-uuid", "Nama")
            .await
            .expect_err("uuid invalid");
        assert!(matches!(err, DomainError::Validation { .. }));
    }
}
