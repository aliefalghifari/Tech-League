-- 0009_financial_order_income_defaults.sql
-- FIN-02: penanda default kategori/akun per toko untuk pencatatan pendapatan
-- order, backfill toko yang sudah ada, dan idempotency key cash movement order.

BEGIN;

ALTER TABLE financial_categories
    ADD COLUMN is_default boolean NOT NULL DEFAULT false;

ALTER TABLE financial_accounts
    ADD COLUMN is_default boolean NOT NULL DEFAULT false;

-- Satu kategori default per toko dan tipe transaksi.
CREATE UNIQUE INDEX financial_categories_store_default_key
    ON financial_categories (store_id, transaction_type)
    WHERE is_default = true;

-- Satu akun default per toko (akun penerima pembayaran order).
CREATE UNIQUE INDEX financial_accounts_store_default_key
    ON financial_accounts (store_id)
    WHERE is_default = true;

-- Backfill toko existing: kategori pendapatan sistem dan akun kas default.
INSERT INTO financial_categories
    (store_id, name, transaction_type, expense_type, is_system, is_active, is_default)
SELECT s.id, 'Penjualan', 'income', NULL, true, true, true
FROM stores s;

INSERT INTO financial_accounts
    (store_id, name, account_type, opening_balance, opening_balance_at, is_active, is_default)
SELECT s.id, 'Kas', 'cash', 0, now(), true, true
FROM stores s;

ALTER TABLE financial_cash_movements
    ADD COLUMN idempotency_key text,
    ADD CONSTRAINT financial_cash_movements_idempotency_key_check
        CHECK (
            idempotency_key IS NULL
            OR char_length(btrim(idempotency_key)) BETWEEN 1 AND 200
        ),
    ADD CONSTRAINT financial_cash_movements_idempotency_key_key
        UNIQUE (idempotency_key);

COMMIT;
