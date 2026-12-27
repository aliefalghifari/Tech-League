-- 0010_stock_movement_actor_store_members.sql
-- AXUM-10: validasi aktor `stock_movements.created_by` memakai keanggotaan
-- `store_members` (model multi-tenant Axum) dengan fallback kompatibilitas
-- data legacy yang masih memiliki `users.store_id`. Runtime Axum tidak
-- membaca `users.store_id`; fallback ini hanya menjaga jalur legacy tetap utuh.

BEGIN;

CREATE OR REPLACE FUNCTION enforce_stock_movement_integrity() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    product_store uuid;
    actor_exists boolean;
    actor_matches boolean;
    reference_store uuid;
BEGIN
    SELECT store_id INTO product_store FROM products WHERE id = NEW.product_id;
    IF product_store IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23503', MESSAGE = 'pergerakan stok merujuk produk yang tidak ada';
    END IF;

    IF NEW.created_by IS NOT NULL THEN
        SELECT EXISTS (SELECT 1 FROM users WHERE id = NEW.created_by)
        INTO actor_exists;
        IF NOT actor_exists THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'stock_movements: pembuat harus pengguna dari toko produk yang sama';
        END IF;

        SELECT EXISTS (
            SELECT 1
            FROM store_members
            WHERE user_id = NEW.created_by AND store_id = product_store
        ) OR EXISTS (
            SELECT 1
            FROM users
            WHERE id = NEW.created_by AND store_id = product_store
        )
        INTO actor_matches;
        IF NOT actor_matches THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'stock_movements: pembuat harus pengguna dari toko produk yang sama';
        END IF;
    END IF;

    IF NEW.reference_type = 'order' AND NEW.reference_id IS NOT NULL THEN
        SELECT store_id INTO reference_store FROM orders WHERE id = NEW.reference_id;
        IF reference_store IS NULL OR reference_store IS DISTINCT FROM product_store THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'stock_movements: referensi pesanan harus berasal dari toko yang sama';
        END IF;
    ELSIF NEW.reference_type = 'qc_inspection' AND NEW.reference_id IS NOT NULL THEN
        SELECT store_id INTO reference_store FROM qc_inspections WHERE id = NEW.reference_id;
        IF reference_store IS NULL OR reference_store IS DISTINCT FROM product_store THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'stock_movements: referensi inspeksi QC harus berasal dari toko yang sama';
        END IF;
    END IF;

    RETURN NEW;
END;
$$;

COMMIT;
