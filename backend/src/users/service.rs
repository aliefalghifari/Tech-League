//! Business logic pengelolaan pengguna; tidak bergantung pada Axum/HTTP.

use crate::auth::password::hash_password_async;
use crate::domain::DomainError;

use super::model::{NewUser, PlatformRole, UpdateUser, User, UserListQuery, UserPage};
use super::repository::{RepositoryError, UserRepository};
use super::validation;

pub const DEFAULT_PAGE_LIMIT: u32 = 20;
pub const MAX_PAGE_LIMIT: u32 = 100;
pub const MAX_SEARCH_CHARS: usize = 100;

pub struct CreateUserInput {
    pub full_name: String,
    pub email: String,
    pub password: String,
    pub platform_role: PlatformRole,
    pub timezone: Option<String>,
}

#[derive(Default)]
pub struct UpdateUserInput {
    pub full_name: Option<String>,
    pub email: Option<String>,
    pub platform_role: Option<PlatformRole>,
    pub timezone: Option<String>,
}

pub struct ListUsersInput {
    pub page: u32,
    pub limit: u32,
    pub search: Option<String>,
}

pub(crate) fn map_repository_error(err: RepositoryError) -> DomainError {
    match err {
        RepositoryError::DuplicateEmail => DomainError::conflict("Email sudah terdaftar."),
        RepositoryError::InvalidTimezone => DomainError::validation_field(
            "timezone",
            "Zona waktu harus berupa nama IANA yang valid, misalnya Asia/Jakarta.",
        ),
        RepositoryError::Backend(detail) => DomainError::internal(detail),
    }
}

fn hash_error(err: crate::auth::AuthError) -> DomainError {
    DomainError::internal(format!("gagal meng-hash password: {err}"))
}

pub async fn create_user<R: UserRepository + ?Sized>(
    repo: &R,
    input: CreateUserInput,
) -> Result<User, DomainError> {
    let full_name = validation::normalize_name(&input.full_name)?;
    let email = validation::normalize_email(&input.email)?;
    validation::validate_password(&input.password)?;
    let timezone = validation::normalize_timezone(
        input
            .timezone
            .as_deref()
            .unwrap_or(validation::DEFAULT_TIMEZONE),
    )?;
    let password_hash = hash_password_async(input.password)
        .await
        .map_err(hash_error)?;

    repo.create(NewUser {
        full_name,
        email,
        password_hash,
        platform_role: input.platform_role,
        timezone,
    })
    .await
    .map_err(map_repository_error)
}

pub async fn list_users<R: UserRepository + ?Sized>(
    repo: &R,
    input: ListUsersInput,
) -> Result<UserPage, DomainError> {
    if input.page < 1 {
        return Err(DomainError::validation_field("page", "page minimal 1."));
    }
    if !(1..=MAX_PAGE_LIMIT).contains(&input.limit) {
        return Err(DomainError::validation_field(
            "limit",
            format!("limit harus di antara 1 dan {MAX_PAGE_LIMIT}."),
        ));
    }
    let search = input
        .search
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty());
    if let Some(search) = &search
        && search.chars().count() > MAX_SEARCH_CHARS
    {
        return Err(DomainError::validation_field(
            "search",
            format!("search maksimal {MAX_SEARCH_CHARS} karakter."),
        ));
    }

    repo.list(UserListQuery {
        page: input.page,
        limit: input.limit,
        search,
    })
    .await
    .map_err(map_repository_error)
}

pub async fn get_user<R: UserRepository + ?Sized>(repo: &R, id: &str) -> Result<User, DomainError> {
    repo.find_by_id(id)
        .await
        .map_err(map_repository_error)?
        .ok_or_else(|| DomainError::not_found("Pengguna tidak ditemukan."))
}

pub async fn update_user<R: UserRepository + ?Sized>(
    repo: &R,
    id: &str,
    input: UpdateUserInput,
) -> Result<User, DomainError> {
    if input.full_name.is_none()
        && input.email.is_none()
        && input.platform_role.is_none()
        && input.timezone.is_none()
    {
        return Err(DomainError::validation(
            "Tidak ada field pengguna yang diperbarui.",
        ));
    }
    let update = UpdateUser {
        full_name: input
            .full_name
            .as_deref()
            .map(validation::normalize_name)
            .transpose()?,
        email: input
            .email
            .as_deref()
            .map(validation::normalize_email)
            .transpose()?,
        platform_role: input.platform_role,
        timezone: input
            .timezone
            .as_deref()
            .map(validation::normalize_timezone)
            .transpose()?,
    };

    repo.update(id, update)
        .await
        .map_err(map_repository_error)?
        .ok_or_else(|| DomainError::not_found("Pengguna tidak ditemukan."))
}

pub async fn deactivate_user<R: UserRepository + ?Sized>(
    repo: &R,
    id: &str,
) -> Result<(), DomainError> {
    if repo.deactivate(id).await.map_err(map_repository_error)? {
        Ok(())
    } else {
        Err(DomainError::not_found("Pengguna tidak ditemukan."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::users::repository::InMemoryUserRepository;

    fn input(email: &str, platform_role: PlatformRole) -> CreateUserInput {
        CreateUserInput {
            full_name: "Alief".to_owned(),
            email: email.to_owned(),
            password: "kata-sandi-kuat".to_owned(),
            platform_role,
            timezone: None,
        }
    }

    #[tokio::test]
    async fn creates_user_with_hashed_password_and_platform_role() {
        let repo = InMemoryUserRepository::new();
        let user = create_user(&repo, input("Alief@Example.com", PlatformRole::User))
            .await
            .expect("create");
        assert_eq!(user.email, "alief@example.com");
        assert_eq!(user.platform_role, PlatformRole::User);
        assert!(user.is_active);
        assert_ne!(user.password_hash, "kata-sandi-kuat");
        assert!(user.password_hash.starts_with("$argon2"));
        assert!(!user.created_at.is_empty());
    }

    #[tokio::test]
    async fn rejects_duplicate_email_case_insensitively() {
        let repo = InMemoryUserRepository::new();
        create_user(&repo, input("alief@example.com", PlatformRole::User))
            .await
            .expect("create");
        let error = create_user(&repo, input("ALIEF@example.com", PlatformRole::User))
            .await
            .expect_err("duplikat ditolak");
        assert!(matches!(error, DomainError::Conflict(_)));
    }

    #[tokio::test]
    async fn rejects_invalid_registration_input() {
        let repo = InMemoryUserRepository::new();
        let invalid = input("bukan-email", PlatformRole::User);
        assert!(matches!(
            create_user(&repo, invalid).await,
            Err(DomainError::Validation { .. })
        ));

        let mut short = input("a@example.com", PlatformRole::User);
        short.password = "pendek".to_owned();
        assert!(matches!(
            create_user(&repo, short).await,
            Err(DomainError::Validation { .. })
        ));
    }

    #[tokio::test]
    async fn lists_updates_and_deactivates_users() {
        let repo = InMemoryUserRepository::new();
        let user = create_user(&repo, input("alief@example.com", PlatformRole::User))
            .await
            .expect("create");

        let page = list_users(
            &repo,
            ListUsersInput {
                page: 1,
                limit: 20,
                search: Some("alief".to_owned()),
            },
        )
        .await
        .expect("list");
        assert_eq!(page.total, 1);

        let updated = update_user(
            &repo,
            &user.id,
            UpdateUserInput {
                full_name: Some("  Nama Baru  ".to_owned()),
                email: Some("baru@example.com".to_owned()),
                platform_role: Some(PlatformRole::Admin),
                timezone: Some("Asia/Makassar".to_owned()),
            },
        )
        .await
        .expect("update");
        assert_eq!(updated.full_name, "Nama Baru");
        assert_eq!(updated.email, "baru@example.com");
        assert_eq!(updated.platform_role, PlatformRole::Admin);
        assert_eq!(updated.timezone, "Asia/Makassar");

        deactivate_user(&repo, &user.id).await.expect("deactivate");
        let stored = get_user(&repo, &user.id).await.expect("get");
        assert!(!stored.is_active);
    }

    #[tokio::test]
    async fn update_rejects_duplicate_email_and_missing_user() {
        let repo = InMemoryUserRepository::new();
        create_user(&repo, input("a@example.com", PlatformRole::User))
            .await
            .expect("create a");
        let second = create_user(&repo, input("b@example.com", PlatformRole::User))
            .await
            .expect("create b");

        let duplicate = update_user(
            &repo,
            &second.id,
            UpdateUserInput {
                email: Some("a@example.com".to_owned()),
                ..UpdateUserInput::default()
            },
        )
        .await
        .expect_err("duplikat ditolak");
        assert!(matches!(duplicate, DomainError::Conflict(_)));

        assert!(matches!(
            get_user(&repo, "tidak-ada").await,
            Err(DomainError::NotFound(_))
        ));
        assert!(matches!(
            deactivate_user(&repo, "tidak-ada").await,
            Err(DomainError::NotFound(_))
        ));
    }
}
