# Migrasi PostgreSQL

Skema PostgreSQL untuk backend TechLeague (`docs/api.md`). Target: PostgreSQL 13+.

## File
- `0001_init_schema.sql` — tabel: `store_categories`, `stores`, `users`, `user_sessions`, `products`, `inventory`, `stock_movements`, `orders`, `order_items`, `qc_sops`, `qc_sop_items`, `qc_inspections`, `qc_inspection_checks`; indeks, constraint, trigger `updated_at`.
- `0002_seed_store_categories.sql` — seed 6 kategori toko sesuai `frontend/src/data/categories.ts`.
- `0003_integrity_constraints.sql` — constraint/trigger integritas lintas-toko.
- `0004_users_auth_and_store_members.sql` — AXUM-04: `users.platform_role` + `users.is_active`, `users.store_id` legacy jadi nullable, tabel `store_members` (`owner`/`staff`, unik `user_id`+`store_id`), backfill membership dari `users.store_id`/`users.role`, dan perbaikan FK `refresh_sessions.user_id` ke `users.id` baru bila tabel baseline Supabase itu ada.
- `0006_financial_schema_foundation.sql` — FIN-01: tabel `financial_categories`, `financial_accounts`, `financial_transactions`, `financial_cash_movements`, composite FK antar-store, unique partial index `order_completion`/reversal, trigger integritas dan `updated_at`.

## Menerapkan
Cara disarankan (runner membungkus tiap migrasi + baris ledger `schema_migrations` dalam satu transaksi):

```sh
cd backend && cargo run --bin migrate
```

Alternatif manual via `psql` berurutan dari root proyek:

```sh
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/migrations/0001_init_schema.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/migrations/0002_seed_store_categories.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/migrations/0003_integrity_constraints.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/migrations/0004_users_auth_and_store_members.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f backend/migrations/0006_financial_schema_foundation.sql
```

Di dalam transaksi (`BEGIN`/`COMMIT`) per file; jika gagal, tidak ada yang tersimpan sebagian. Runner membuang statement kontrol transaksi tingkat atas dari skrip agar DDL dan pencatatan ledger commit/rollback bersama, jadi jangan menaruh `COMMIT` di tengah skrip atau DDL non-transaksional (mis. `CREATE INDEX CONCURRENTLY`).

## Baseline Supabase sebelum AXUM-04 (satu kali)

Database Supabase yang sudah ada sebelum AXUM-04 berisi `public.users` lama (kolom `name`, tanpa `full_name`/`platform_role`/`store_id`) dan `refresh_sessions`. Tabel itu bentrok dengan `0001_init_schema.sql`, jadi sebelum pertama kali menjalankan runner pada database tersebut:

1. Backup kedua tabel (mis. `pg_dump`).
2. Rename tabel lama beserta constraint-nya agar nama constraint tidak bentrok dengan tabel `users` baru dari `0001`:

```sql
BEGIN;
ALTER TABLE public.users RENAME TO users_supabase_legacy;
ALTER TABLE public.users_supabase_legacy
    RENAME CONSTRAINT users_pkey TO users_supabase_legacy_pkey;
ALTER TABLE public.users_supabase_legacy
    RENAME CONSTRAINT users_email_key TO users_supabase_legacy_email_key;
COMMIT;
```

3. Jalankan `cargo run --bin migrate` dari `backend/` dengan `DATABASE_URL` Supabase Session Pooler (port 5432). Runner menerapkan `0001`–`0004`; `0004` mengarahkan ulang FK `refresh_sessions.user_id` ke `users.id` baru.
4. Jangan menghapus `users_supabase_legacy` tanpa persetujuan; tabel legacy (`users.role`, `users.store_id`) dipertahankan untuk kompatibilitas.

Catatan TLS: Session Pooler memakai rantai sertifikat **Supabase Root 2021 CA** yang tidak ada di trust store OS, sehingga koneksi `postgres`/native-tls gagal verifikasi bila `DATABASE_SSL_ROOT_CERT` kosong. Isi env tersebut dengan file CA root Supabase (tetap ke host/port Session Pooler dari `DATABASE_URL`).

Database baru/kosong tidak memerlukan langkah rename ini. Database legacy repo (13 tabel, `users` dengan `full_name`/`store_id`) cukup menjalankan runner untuk menerapkan `0004`.

## Aturan
- File migrasi yang sudah diterapkan **jangan diubah**. Perubahan skema = file baru bernomor urut (`0004_...sql`).
- Semua perubahan skema lewat migrasi SQL; tidak ada ORM.
- Waktu disimpan sebagai `timestamptz`; uang sebagai `bigint` rupiah (tanpa desimal); ID sebagai `uuid` (`gen_random_uuid()`).
- `users.platform_role` hanya `user`/`admin`; store role (`owner`/`staff`) hanya di `store_members`.
