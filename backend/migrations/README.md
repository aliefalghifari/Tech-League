# Migrasi PostgreSQL

Skema PostgreSQL untuk backend TechLeague (`docs/api.md`). Target: PostgreSQL 13+.

## File
- `0001_init_schema.sql` — tabel: `store_categories`, `stores`, `users`, `user_sessions`, `products`, `inventory`, `stock_movements`, `orders`, `order_items`, `qc_sops`, `qc_sop_items`, `qc_inspections`, `qc_inspection_checks`; indeks, constraint, trigger `updated_at`.
- `0002_seed_store_categories.sql` — seed 6 kategori toko sesuai `frontend/src/data/categories.ts`.
- `0003_integrity_constraints.sql` — constraint/trigger integritas lintas-toko.
- `0004_users_auth_and_store_members.sql` — AXUM-04: `users.platform_role` + `users.is_active`, `users.store_id` legacy jadi nullable, tabel `store_members` (`owner`/`staff`, unik `user_id`+`store_id`), backfill membership dari `users.store_id`/`users.role`, dan perbaikan FK `refresh_sessions.user_id` ke `users.id` baru bila tabel baseline Supabase itu ada.
- `0005_refresh_sessions.sql` — AXUM-06: tabel `refresh_sessions` untuk refresh token opaque (hash SHA-256, rotasi, expiry, dan pencabutan).
- `0006_financial_schema_foundation.sql` — FIN-01: tabel `financial_categories`, `financial_accounts`, `financial_transactions`, `financial_cash_movements`, composite FK antar-store, unique partial index `order_completion`/reversal, trigger integritas dan `updated_at`.
- `0007_financial_void_cash_movement_guard.sql` — FIN-01A: memperbarui trigger `financial_cash_movements_integrity` agar cash movement baru hanya boleh dibuat untuk transaksi berstatus `posted` (transaksi `void` ditolak) tanpa mengubah aturan reversal historis.
- `0008_financial_void_reversal_guard.sql` — FIN-01B: memperbarui trigger `financial_cash_movements_integrity` agar transaksi `void` tetap menolak cash movement biasa tetapi menerima reversal valid, menolak reversal terhadap reversal, serta mengunci baris transaksi induk (`FOR SHARE`) sebelum membaca status untuk mencegah race void vs insert movement.
- `0009_financial_order_income_defaults.sql` — FIN-02: kolom `is_default` pada `financial_categories` dan `financial_accounts` dengan unique partial index per toko, backfill kategori sistem `Penjualan` dan akun kas `Kas` untuk toko existing, serta kolom `financial_cash_movements.idempotency_key` dengan unique constraint untuk idempotensi inflow order.
- `0010_stock_movement_actor_store_members.sql` — AXUM-10: memperbarui trigger `stock_movements_integrity` agar aktor `created_by` divalidasi melalui `store_members` untuk toko produk (dengan fallback kompatibilitas `users.store_id` untuk data legacy); runtime Axum tetap tidak memakai `users.store_id`.
- `0011_fixed_expense_templates_reminders.sql` — FIN-03A: menambahkan `users.timezone` (default `Asia/Jakarta`, validasi IANA via `pg_timezone_names`), tabel `fixed_expense_templates` dan `fixed_expense_reminders` dengan composite FK tenant-scoping, unique `(template_id, due_date)` dan `actual_transaction_id`, constraint status/konfirmasi, trigger kategori fixed, serta index query reminder per toko/status/tanggal.
- `0012_financial_transaction_corrections.sql` — FIN-04: mengganti unique partial index `order_completion` menjadi `financial_transactions_order_completion_posted_order_key` (maksimal satu income posted per order; income lama void tetap tersimpan), menambah unique `order_items (id, order_id)`, serta tabel histori `order_financial_corrections`, `order_financial_correction_items`, dan audit cash adjustment `order_financial_cash_adjustments` dengan composite FK tenant-scoping, check, unique relasi, dan index query.
- `0013_order_payment_account_selection.sql` — FIN-06: menambah `orders.payment_account_id uuid` nullable (kompatibilitas order historis), composite FK tenant-scoped `(payment_account_id, store_id)` → `financial_accounts (id, store_id)` dengan `ON DELETE RESTRICT`, index `(store_id, payment_account_id)`, serta backfill aman order lama ke akun default aktif toko bila tersedia (order lain tetap `NULL` dan memakai fallback FIN-02 saat inflow).
- `0014_default_fixed_expense_category_other.sql` — FIN-08: unique partial index `financial_categories_system_other_fixed_key` yang hanya membatasi duplikat kategori sistem `Other` fixed per toko, serta backfill idempotent kategori sistem `Other` (`expense`/`fixed`, `is_system = true`, `is_active = true`, `is_default = false`) untuk toko existing yang belum memiliki target seed (`name = 'Other'`, `transaction_type = 'expense'`, `expense_type = 'fixed'`, `is_system = true`); kategori user non-system bernama `Other` tidak diubah.

## Menerapkan
Cara disarankan (runner membungkus tiap migrasi + baris ledger `schema_migrations` dalam satu transaksi, melewati versi yang sudah tercatat di ledger, dan memverifikasi checksum file lama):

```sh
cd backend && cargo run --bin migrate
```

Alternatif manual via `psql` hanya untuk database kosong atau bila runner tidak tersedia. Jalur ini harus mencatat ledger `schema_migrations` yang sama agar konsisten dengan runner; jangan mencampur database yang sudah dimigrasi manual dengan runner tanpa ledger tersebut. Dari `backend/`:

```sh
export DATABASE_URL='postgres://user:pass@host:5432/db'
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 <<'SQL'
CREATE TABLE IF NOT EXISTS schema_migrations (
    version     text PRIMARY KEY,
    checksum    text NOT NULL,
    applied_at  timestamptz NOT NULL DEFAULT now()
);
SQL

for file in \
    migrations/0001_init_schema.sql \
    migrations/0002_seed_store_categories.sql \
    migrations/0003_integrity_constraints.sql \
    migrations/0004_users_auth_and_store_members.sql \
    migrations/0005_refresh_sessions.sql \
    migrations/0006_financial_schema_foundation.sql \
    migrations/0007_financial_void_cash_movement_guard.sql \
    migrations/0008_financial_void_reversal_guard.sql \
    migrations/0009_financial_order_income_defaults.sql \
    migrations/0010_stock_movement_actor_store_members.sql \
    migrations/0011_fixed_expense_templates_reminders.sql \
    migrations/0012_financial_transaction_corrections.sql \
    migrations/0013_order_payment_account_selection.sql \
    migrations/0014_default_fixed_expense_category_other.sql
do
    version="$(basename "$file")"
    applied="$(psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -tAc \
        "SELECT 1 FROM schema_migrations WHERE version = '$version'")"
    if [ "$applied" = "1" ]; then
        echo "lewati $version (sudah tercatat di schema_migrations)"
        continue
    fi
    psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -f "$file"
    checksum="$(sha256sum "$file" | awk '{print $1}')"
    psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c \
        "INSERT INTO schema_migrations (version, checksum) VALUES ('$version', '$checksum') ON CONFLICT (version) DO NOTHING"
done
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

3. Jalankan `cargo run --bin migrate` dari `backend/` dengan `DATABASE_URL` Supabase Session Pooler (port 5432). Runner menerapkan seluruh migrasi yang belum tercatat (saat ini `0001`–`0014`); `0004` mengarahkan ulang FK `refresh_sessions.user_id` ke `users.id` baru.
4. Jangan menghapus `users_supabase_legacy` tanpa persetujuan; tabel legacy (`users.role`, `users.store_id`) dipertahankan untuk kompatibilitas.

Catatan TLS: Session Pooler memakai rantai sertifikat **Supabase Root 2021 CA** yang tidak ada di trust store OS, sehingga koneksi `postgres`/native-tls gagal verifikasi bila `DATABASE_SSL_ROOT_CERT` kosong. Isi env tersebut dengan file CA root Supabase (tetap ke host/port Session Pooler dari `DATABASE_URL`).

Database baru/kosong tidak memerlukan langkah rename ini. Database legacy repo (13 tabel, `users` dengan `full_name`/`store_id`) cukup menjalankan runner untuk menerapkan migrasi yang belum tercatat (`0004` sampai versi terbaru, saat ini `0014`).

## Aturan
- File migrasi yang sudah diterapkan **jangan diubah**. Perubahan skema = file baru bernomor urut berikutnya setelah versi terbaru (saat ini `0014_default_fixed_expense_category_other.sql`).
- Semua perubahan skema lewat migrasi SQL; tidak ada ORM.
- Waktu disimpan sebagai `timestamptz`; uang sebagai `bigint` rupiah (tanpa desimal); ID sebagai `uuid` (`gen_random_uuid()`).
- `users.platform_role` hanya `user`/`admin`; store role (`owner`/`staff`) hanya di `store_members`.
