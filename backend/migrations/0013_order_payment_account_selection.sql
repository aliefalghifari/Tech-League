-- 0013_order_payment_account_selection.sql
-- FIN-06: akun pembayaran terpilih pada order.
--
-- Kolom nullable untuk kompatibilitas order historis; order baru wajib
-- memiliki akun melalui validasi aplikasi. Backfill hanya dilakukan bila toko
-- memiliki akun default aktif yang valid; selebihnya dibiarkan NULL dan
-- mengikuti fallback FIN-02 pada saat inflow dibuat.

BEGIN;

ALTER TABLE orders
    ADD COLUMN payment_account_id uuid;

UPDATE orders o
SET payment_account_id = fa.id
FROM financial_accounts fa
WHERE fa.store_id = o.store_id
  AND fa.is_default = true
  AND fa.is_active = true
  AND o.payment_account_id IS NULL;

ALTER TABLE orders
    ADD CONSTRAINT orders_payment_account_fkey
        FOREIGN KEY (payment_account_id, store_id)
        REFERENCES financial_accounts (id, store_id)
        ON DELETE RESTRICT;

CREATE INDEX orders_store_payment_account_idx
    ON orders (store_id, payment_account_id);

COMMIT;
