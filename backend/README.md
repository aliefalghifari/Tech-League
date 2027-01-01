# Backend TechLeague

Backend Rust (edition 2024, `#![forbid(unsafe_code)]`) dengan HTTP server Axum dan PostgreSQL 13+.
Seluruh endpoint dan kontrak API v1 ada di `docs/api.md`.

## Konfigurasi environment

Salin `.env.example` menjadi `.env` (di root repo atau di `backend/`), lalu isi nilainya. File `.env`
sudah di-gitignore; jangan commit kredensial atau secret.

Backend memuat `.env` otomatis saat startup (`src/env.rs`): file dicari dari working directory lalu
naik ke parent, sehingga `cargo run --bin tech-league-backend` dari `backend/` memuat
`backend/.env` dan dari root repo memuat `.env` root. Variabel environment proses selalu menang
atas isi `.env` (cocok untuk production/CI). Jangan menulis variabel yang sama dua kali di satu file
`.env`: loader memakai kemunculan pertama, jadi baris kosong di atas nilai sebenarnya akan menang.

| Variable | Wajib | Default | Keterangan |
| --- | --- | --- | --- |
| `DATABASE_URL` | ya | – | URL PostgreSQL, mis. `postgres://user:pass@host:5432/db`. Pool SQLx membutuhkan format URL (bukan `key=value` libpq). Kredensial tidak pernah dicetak ke log/error. |
| `DATABASE_SSL_ROOT_CERT` | wajib untuk pool SQLx / koneksi TLS | – | Path sertifikat CA root database, mis. `cert/prod-ca-2021.crt`. Path relatif dicari dari working directory lalu folder `backend/` (`CARGO_MANIFEST_DIR`). |
| `DATABASE_POOL_SIZE` | tidak | `8` | Jumlah maksimum koneksi pool (1–64). |
| `DATABASE_ACQUIRE_TIMEOUT_MS` | tidak | `5000` | Batas waktu menunggu koneksi dari pool (100–120000 ms). |
| `JWT_SECRET` | ya | – | Secret JWT minimal 32 byte; jangan pakai nilai contoh. |
| `HOST` / `PORT` | tidak | `127.0.0.1` / `8080` | Alamat bind server HTTP. |
| `APP_ENV` | tidak | `development` | Profil runtime: `development` \| `production`. Pada `production`, `ALLOWED_ORIGINS` wajib eksplisit tanpa origin loopback/localhost dan `COOKIE_SECURE` wajib `true`. |
| `ALLOWED_ORIGINS` | tidak | `http://localhost:5173,http://127.0.0.1:5173` (hanya development) | Origin CORS, dipisah koma; tanpa wildcard/path. |
| `JWT_TTL_MINUTES` | tidak | `15` | Masa berlaku access token JWT dalam menit (1–1440). |
| `REFRESH_TOKEN_TTL_DAYS` | tidak | `30` | Masa berlaku refresh session dalam hari (1–365). |
| `COOKIE_SECURE` | tidak | `false` (wajib `true` di production) | Menambahkan atribut `Secure` pada cookie `scm_refresh`. |
| `HTTP_MAX_CONNECTIONS` / `HTTP_QUEUE_SIZE` | tidak | `64` / `64` | Batas koneksi/antrean server HTTP. |
| `AUTH_RATE_LIMIT_MAX` / `AUTH_RATE_LIMIT_WINDOW_SECS` | tidak | `10` / `60` | Rate limit endpoint auth per IP. |
| `LOG_LEVEL` | tidak | `info` | `error` \| `warn` \| `info` \| `debug`. |
| `TEST_DATABASE_URL` | tidak (test) | – | Database khusus test integrasi; jangan arahkan test destruktif ke produksi. |
| `TEST_DATABASE_SSL_ROOT_CERT` | tidak (test) | – | CA root untuk server database test yang dipakai `tests/sqlx_pool.rs`. |

Detail tambahan ada di komentar `.env.example`.

## TLS database (AXUM-05)

Modul `backend/src/db/sqlx_pool.rs` menyediakan pool `sqlx::PgPool` asinkron dengan aturan keamanan:

- TLS selalu aktif; mode koneksi dipaksa `VerifyFull` (enkripsi + verifikasi rantai sertifikat
  terhadap CA + verifikasi hostname) memakai rustls.
- Tidak ada fallback otomatis ke koneksi tanpa TLS. URL dengan `sslmode=disable` ditolak.
- Sertifikat CA dibaca dari `DATABASE_SSL_ROOT_CERT`; file harus ada dan berisi blok PEM
  `CERTIFICATE` yang valid. Jika tidak, koneksi gagal dengan error eksplisit.
- Error koneksi/pool disanitasi: `DATABASE_URL` dan password tidak pernah muncul di pesan error
  atau output `Debug`.
- Untuk Supabase Session Pooler (port 5432), set `DATABASE_SSL_ROOT_CERT=cert/prod-ca-2021.crt`.
  File `backend/cert/` bersifat lokal (gitignored), jadi sediakan CA tersebut di environment
  yang menjalankan backend. Jangan mengganti target koneksi ke Direct Connection/Transaction Pooler.

## Integrasi SQLx & autentikasi (AXUM-06)

`main.rs` membuat `SqlxPool` satu kali saat startup (gagal bila koneksi/TLS gagal), lalu
menyuntikkannya ke `AppState::from_config`. Repository pengguna (`PostgresUserRepository`),
refresh session, dan route Axum `/api/v1/auth/*` + `/api/v1/users/*` memakai pool yang sama;
tidak ada fallback in-memory pada jalur production.

Contoh pemakaian modul:

```rust
use tech_league_backend::config::Config;
use tech_league_backend::db::sqlx_pool::{SqlxPool, SqlxPoolConfig};

let config = Config::from_env()?;
let pool_config = SqlxPoolConfig::from_config(&config)?; // DATABASE_SSL_ROOT_CERT wajib
let pool = SqlxPool::connect(pool_config).await?;
pool.health_check().await?; // menjalankan SELECT 1 melalui pool
```

Endpoint Axum aktif: register, login, refresh (cookie `scm_refresh`), logout, me, dan
`/users` (admin). Access token JWT default berlaku 15 menit (`JWT_TTL_MINUTES`); refresh
session disimpan sebagai hash SHA-256 di PostgreSQL (`0005_refresh_sessions.sql`).

## Menjalankan backend

```sh
cp .env.example .env   # isi nilai; jangan commit .env (boleh diletakkan di root repo atau backend/)
cd backend
cargo run --bin migrate
cargo run --bin tech-league-backend
```

`cargo run` polos ambigu karena ada dua binary (`migrate` dan `tech-league-backend`); sebutkan
`--bin`. `tech-league-backend` memeriksa koneksi dan kesiapan skema lewat `DATABASE_URL` +
`DATABASE_SSL_ROOT_CERT`, lalu menjalankan server Axum (`GET /health` mengembalikan
`{"status":"ok"}` tanpa mengubah kontrak). Untuk database kosong, terapkan migrasi lebih dahulu
(lihat `backend/migrations/README.md`).

## Menjalankan test

Unit test (offline, tanpa database):

```sh
cd backend
cargo test --offline --lib db::sqlx_pool
```

Integration test pool SQLx (`tests/sqlx_pool.rs`) membutuhkan database test yang mendukung TLS
beserta CA root yang menandatangani sertifikat server test:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test sqlx_pool
```

Integration test PostgreSQL auth (`tests/axum_postgres_auth.rs`) membutuhkan database test yang
sudah dimigrasi (termasuk `0005_refresh_sessions.sql`) dan mendukung TLS beserta CA root:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test axum_postgres_auth
```

Test `tests/axum_postgres_auth.rs` mencakup alur register/login/refresh/logout, akun nonaktif,
CRUD admin, JWT kedaluwarsa, dan rotasi refresh konkuren. Bila `TEST_DATABASE_URL` atau
`TEST_DATABASE_SSL_ROOT_CERT` tidak di-set, test database dilewati di lokal; pada CI
(`CI=true`/`GITHUB_ACTIONS`/`GITLAB_CI`) atau `REQUIRE_TEST_DATABASE=1`, test database wajib
berjalan dan test gagal bila env tersebut tidak tersedia.

Integration test pencatatan pendapatan order (`tests/fin02_income_recording.rs`, FIN-02) memakai
`TEST_DATABASE_URL` database test yang sudah dimigrasi sampai `0009_financial_order_income_defaults.sql`
(tanpa perlu CA tambahan bila koneksi lokal non-TLS). Test mencakup completion/payment order,
cash inflow pada `paid_at`, idempotency dan konkurensi completion/payment dengan koneksi terpisah,
rollback saat kategori/akun/cash movement gagal, isolasi toko dan aktor non-anggota, order total 0,
serta regresi pengurangan stok saat `shipped` dan perilaku refund yang belum memiliki reversal:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
cargo test --offline --test fin02_income_recording
```

Integration test pengeluaran tetap (`tests/fin03a_fixed_expense.rs`, FIN-03A) memakai database test
bermigrasi sampai `0011_fixed_expense_templates_reminders.sql` dengan TLS + CA root (route Axum
memakai `SqlxPool`). Test mencakup validasi template/kategori, otorisasi owner/staff/non-member/
lintas toko, generation on-demand/catch-up/konkurensi, timezone pengguna, konfirmasi pembayaran
atomik ke `financial_transactions`/`financial_cash_movements`, rollback, dan duplikat konkuren:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test fin03a_fixed_expense
```

Integration test akun finansial (`tests/fin05_financial_accounts.rs`, FIN-05) memakai database test
bermigrasi sampai `0009_financial_order_income_defaults.sql` atau lebih baru dengan TLS + CA root
(route Axum memakai `SqlxPool`). Test mencakup create `cash`/`bank`/`ewallet` beserta row database,
default `openingBalance`/`openingBalanceAt` dan nilai eksplisit, akun baru aktif/non-default tanpa
mengubah default `Kas` FIN-02, list + filter `isActive` + urutan stabil, otorisasi owner/staff,
isolasi tenant/non-member `404`, validasi input tanpa row parsial, dan create bersamaan:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test fin05_financial_accounts
```

Integration test transaksi finansial & koreksi order (`tests/fin04_financial_transactions.rs`, FIN-04)
memakai database test bermigrasi sampai `0012_financial_transaction_corrections.sql` dengan TLS + CA
root (route Axum memakai `SqlxPool`). Test mencakup daftar/detail/filter/pagination transaksi,
pencatatan manual income/expense variable dan penolakan input tanpa baris parsial, void/reversal
(termasuk fixed expense FIN-03A, partial reversal, tanpa movement, duplikat konkuren, rollback
terinjeksi), otorisasi owner/staff/non-member/lintas toko, serta koreksi harga order paid/unpaid,
histori, cash adjustment, rollback, dan konkurensi `expectedUpdatedAt`:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test fin04_financial_transactions
```

Integration test pemilihan akun pembayaran order (`tests/fin06_order_payment_accounts.rs`, FIN-06)
memakai database test bermigrasi sampai `0013_order_payment_account_selection.sql` dengan TLS + CA
root. Test mencakup create order dengan akun `cash`/`bank`/`ewallet` aktif dan penyimpanan
`payment_account_id`, respons list/detail/create/update dengan `paymentAccount`, penolakan input
tanpa order/item parsial, owner mengubah akun hanya saat `unpaid` dan belum ada cash movement,
penolakan akun nonaktif/lintas toko, inflow FIN-02 memakai akun order pada kedua jalur pembayaran,
fallback row historis `NULL` ke akun default, rollback kegagalan cash movement, serta serialisasi
pergantian akun vs pembayaran bersamaan:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test fin06_order_payment_accounts
```

Integration test kategori finansial (`tests/fin07_financial_categories.rs`, FIN-07) memakai database
test bermigrasi sampai `0014_default_fixed_expense_category_other.sql` dengan TLS + CA root. Test
mencakup create income/expense fixed/expense variable, atribut sistem/default kategori `Penjualan`
dan kategori sistem `Other` FIN-08, list + filter/urutan, rename, activate/deactivate idempotent,
perlindungan kategori sistem `409`, otorisasi owner/staff, non-member/lintas toko `404`, validasi
tanpa row parsial, integrasi kategori dengan FIN-04/FIN-03A, konkurensi rename, dan rollback
kegagalan DB:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test fin07_financial_categories
```

Integration test kategori sistem fixed expense `Other` (`tests/fin08_default_fixed_expense_category.rs`,
FIN-08) memakai database test bermigrasi sampai `0014_default_fixed_expense_category_other.sql` dengan
TLS + CA root. Test mencakup backfill idempotent toko existing, kategori user non-system `Other`
tetap utuh, target sistem existing tidak diduplikasi, provisioning toko baru (`Penjualan`, `Other`,
`Kas`) atomik + rollback kegagalan insert `Other`, unique partial index anti-duplikasi yang tidak
membatasi kategori user/lain, integrasi FIN-07 + FIN-03A tanpa membuat expense saat template/reminder,
konfirmasi reminder membuat fixed expense/outflow dengan kategori snapshot, dan isolasi tenant:

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test fin08_default_fixed_expense_category
```

Integration test keamanan & isolasi toko (`tests/axum_store_security.rs`, AXUM-07/08) memakai
database test bermigrasi yang sama dengan TLS + CA root. Test mencakup AuthN/platform AuthZ,
rate limit `register`/`login`/`refresh` (termasuk tanpa efek samping DB), otorisasi toko
berbasis `store_members` (owner/staff, non-anggota, lintas toko, admin platform tanpa membership,
manipulasi `storeId`) lewat endpoint `/api/v1/stores/{storeId}`, serta konsistensi authorization
atomik pada operasi konkuren (revocation membership, perubahan role, dan deaktivasi akun vs
`PATCH` dengan transaksi PostgreSQL terpisah):

```sh
cd backend
TEST_DATABASE_URL='postgres://user:pass@db-test.internal:5432/techleague_test' \
TEST_DATABASE_SSL_ROOT_CERT='/path/ke/ca-test.crt' \
cargo test --offline --test axum_store_security
```
Test integrasi lama (`db_connection`, `api_flow`, `migration_axum04`) tetap memakai
`TEST_DATABASE_URL` saja (tanpa CA tambahan).

Verifikasi lengkap:

```sh
cd backend
cargo fmt --check
cargo test --offline
cargo build --offline
cargo clippy --all-targets --offline -- -D warnings
```

Catatan: Clippy saat ini masih gagal pada 2 lint legacy `too_many_arguments`
(`src/domain/qc/service.rs`, `src/domain/sales/service.rs`) yang berada di luar scope AXUM-05
(ditambah 1 warning legacy `unused variable` di `tests/http_api.rs` saat seluruh target diperiksa);
file FIN-03A, FIN-04, FIN-05, FIN-06, FIN-07, dan FIN-08 lolos clippy dengan allow lint legacy tersebut.
