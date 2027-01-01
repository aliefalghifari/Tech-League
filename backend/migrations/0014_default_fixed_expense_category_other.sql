-- 0014_default_fixed_expense_category_other.sql
-- FIN-08: kategori sistem fixed expense `Other` untuk setiap toko.
--
-- Target seed ditentukan oleh kriteria yang sama dengan locked rule:
-- name = 'Other', transaction_type = 'expense', expense_type = 'fixed',
-- dan is_system = true pada store_id yang sama. Kategori user non-system
-- bernama `Other` tidak diubah dan tidak dianggap sebagai seed sistem.

BEGIN;

-- Tepat satu kategori sistem `Other` fixed per toko; kategori user/lainnya
-- tidak dibatasi oleh index ini.
CREATE UNIQUE INDEX IF NOT EXISTS financial_categories_system_other_fixed_key
    ON financial_categories (store_id)
    WHERE is_system = true
      AND transaction_type = 'expense'
      AND expense_type = 'fixed'
      AND name = 'Other';

-- Backfill hanya untuk toko yang belum memiliki target seed sistem.
INSERT INTO financial_categories
    (store_id, name, transaction_type, expense_type, is_system, is_active, is_default)
SELECT s.id, 'Other', 'expense', 'fixed', true, true, false
FROM stores s
WHERE NOT EXISTS (
    SELECT 1
    FROM financial_categories fc
    WHERE fc.store_id = s.id
      AND fc.name = 'Other'
      AND fc.transaction_type = 'expense'
      AND fc.expense_type = 'fixed'
      AND fc.is_system = true
);

COMMIT;
