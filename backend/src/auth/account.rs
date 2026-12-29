//! Use-case akun publik: registrasi (role `user`) dan login JWT.
//!
//! Berbeda dari [`super::service`] yang mengelola sesi toko legacy; modul ini
//! bekerja di atas abstraksi [`UserRepository`] dan belum menyentuh database.

use crate::domain::DomainError;
use crate::users::service::map_repository_error;
use crate::users::validation;
use crate::users::{NewUser, PlatformRole, User, UserRepository};

use super::password::{dummy_verify_password_async, hash_password_async, verify_password_async};
use super::token::JwtService;

pub struct RegisterInput {
    pub full_name: String,
    pub email: String,
    pub password: String,
    pub timezone: Option<String>,
}

pub struct LoginInput {
    pub email: String,
    pub password: String,
}

#[derive(Debug)]
pub struct LoggedInUser {
    pub user: User,
    pub token: String,
    pub expires_in: i64,
}

fn hash_error(err: super::AuthError) -> DomainError {
    DomainError::internal(format!("gagal meng-hash password: {err}"))
}

fn verify_error(err: super::AuthError) -> DomainError {
    DomainError::internal(format!("gagal memverifikasi password: {err}"))
}

/// Registrasi publik: platform role selalu `user` dan akun langsung aktif.
pub async fn register<R: UserRepository + ?Sized>(
    repo: &R,
    input: RegisterInput,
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
        platform_role: PlatformRole::User,
        timezone,
    })
    .await
    .map_err(map_repository_error)
}

/// Login dengan respons generik agar keberadaan akun tidak terbocorkan.
pub async fn login<R: UserRepository + ?Sized>(
    repo: &R,
    jwt: &JwtService,
    input: LoginInput,
) -> Result<LoggedInUser, DomainError> {
    let email = validation::normalize_email(&input.email)?;
    let Some(user) = repo
        .find_by_email(&email)
        .await
        .map_err(map_repository_error)?
    else {
        dummy_verify_password_async(input.password)
            .await
            .map_err(verify_error)?;
        return Err(DomainError::InvalidCredentials);
    };

    let matches = verify_password_async(input.password, user.password_hash.clone())
        .await
        .map_err(verify_error)?;
    if !matches || !user.is_active {
        return Err(DomainError::InvalidCredentials);
    }

    let issued = jwt
        .issue_user(&user.id, user.platform_role)
        .map_err(|err| DomainError::internal(format!("gagal membuat token: {err}")))?;
    Ok(LoggedInUser {
        user,
        token: issued.token,
        expires_in: jwt.ttl_secs(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::password::hash_password;
    use crate::users::InMemoryUserRepository;

    const SECRET: &[u8] = b"0123456789abcdef0123456789abcdef";

    fn jwt() -> JwtService {
        JwtService::new(SECRET.to_vec(), 3600).expect("JWT test")
    }

    fn register_input(email: &str) -> RegisterInput {
        RegisterInput {
            full_name: "Alief".to_owned(),
            email: email.to_owned(),
            password: "kata-sandi-kuat".to_owned(),
            timezone: None,
        }
    }

    #[tokio::test]
    async fn register_creates_active_user_with_platform_user_role() {
        let repo = InMemoryUserRepository::new();
        let user = register(&repo, register_input("Alief@Example.com"))
            .await
            .expect("register");
        assert_eq!(user.email, "alief@example.com");
        assert_eq!(user.platform_role, PlatformRole::User);
        assert!(user.is_active);
        assert_ne!(user.password_hash, "kata-sandi-kuat");
    }

    #[tokio::test]
    async fn register_rejects_duplicate_email() {
        let repo = InMemoryUserRepository::new();
        register(&repo, register_input("alief@example.com"))
            .await
            .expect("register");
        let error = register(&repo, register_input("ALIEF@example.com"))
            .await
            .expect_err("duplikat");
        assert!(matches!(error, DomainError::Conflict(_)));
    }

    #[tokio::test]
    async fn login_issues_jwt_with_role_claim_and_expiration() {
        let repo = InMemoryUserRepository::new();
        let user = register(&repo, register_input("alief@example.com"))
            .await
            .expect("register");
        let service = jwt();
        let session = login(
            &repo,
            &service,
            LoginInput {
                email: "ALIEF@example.com".to_owned(),
                password: "kata-sandi-kuat".to_owned(),
            },
        )
        .await
        .expect("login");
        assert_eq!(session.user.id, user.id);
        assert_eq!(session.expires_in, 3600);

        let claims = service.verify(&session.token).expect("verify token");
        assert_eq!(claims.sub, user.id);
        assert_eq!(claims.role, Some(PlatformRole::User));
        assert_eq!(claims.store_id, None);
        assert_eq!(claims.exp - claims.iat, 3600);
    }

    #[tokio::test]
    async fn login_rejects_wrong_password_and_unknown_email() {
        let repo = InMemoryUserRepository::new();
        register(&repo, register_input("alief@example.com"))
            .await
            .expect("register");

        for (email, password) in [
            ("alief@example.com", "kata-sandi-salah"),
            ("tidak-ada@example.com", "kata-sandi-kuat"),
        ] {
            let error = login(
                &repo,
                &jwt(),
                LoginInput {
                    email: email.to_owned(),
                    password: password.to_owned(),
                },
            )
            .await
            .expect_err("login harus gagal");
            assert!(matches!(error, DomainError::InvalidCredentials));
        }
    }

    #[tokio::test]
    async fn inactive_account_cannot_login() {
        let repo = InMemoryUserRepository::new();
        let password_hash = hash_password("kata-sandi-kuat").expect("hash");
        let timestamp = crate::users::model::timestamp_now();
        repo.insert(User {
            id: "123e4567-e89b-42d3-a456-426614174000".to_owned(),
            full_name: "Nonaktif".to_owned(),
            email: "nonaktif@example.com".to_owned(),
            password_hash,
            platform_role: PlatformRole::User,
            is_active: false,
            timezone: "Asia/Jakarta".to_owned(),
            created_at: timestamp.clone(),
            updated_at: timestamp,
        });
        let error = login(
            &repo,
            &jwt(),
            LoginInput {
                email: "nonaktif@example.com".to_owned(),
                password: "kata-sandi-kuat".to_owned(),
            },
        )
        .await
        .expect_err("akun nonaktif ditolak");
        assert!(matches!(error, DomainError::InvalidCredentials));
    }

    #[tokio::test]
    async fn login_rejects_malformed_email_as_validation_error() {
        let repo = InMemoryUserRepository::new();
        let error = login(
            &repo,
            &jwt(),
            LoginInput {
                email: "bukan-email".to_owned(),
                password: "kata-sandi-kuat".to_owned(),
            },
        )
        .await
        .expect_err("email invalid");
        assert!(matches!(error, DomainError::Validation { .. }));
    }
}
