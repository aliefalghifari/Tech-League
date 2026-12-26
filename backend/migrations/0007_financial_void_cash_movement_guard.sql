-- 0007_financial_void_cash_movement_guard.sql
-- FIN-01A: tutup temuan audit FIN-01 agar transaksi berstatus void tidak dapat
-- menerima cash movement baru. Aturan integritas dan reversal yang sudah ada
-- dipertahankan; hanya status transaksi yang kini ikut divalidasi.

BEGIN;

CREATE OR REPLACE FUNCTION enforce_financial_cash_movement_integrity() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    tx_type text;
    tx_status text;
    original_transaction_id uuid;
    original_account_id uuid;
    original_direction text;
    original_amount bigint;
    original_store_id uuid;
BEGIN
    SELECT transaction_type, status
    INTO tx_type, tx_status
    FROM financial_transactions
    WHERE id = NEW.transaction_id AND store_id = NEW.store_id;

    IF tx_type IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23503',
            MESSAGE = 'cash movement merujuk transaksi yang tidak ada pada toko yang sama';
    END IF;

    IF tx_status IS DISTINCT FROM 'posted' THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'cash movement hanya boleh dibuat untuk transaksi berstatus posted';
    END IF;

    IF NEW.reversal_of_id IS NULL THEN
        IF (tx_type = 'income' AND NEW.direction <> 'inflow')
            OR (tx_type = 'expense' AND NEW.direction <> 'outflow') THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'cash movement: arah harus sesuai tipe transaksi (income = inflow, expense = outflow)';
        END IF;
    ELSE
        SELECT transaction_id, account_id, direction, amount, store_id
        INTO original_transaction_id, original_account_id, original_direction, original_amount, original_store_id
        FROM financial_cash_movements
        WHERE id = NEW.reversal_of_id;

        IF original_store_id IS NULL THEN
            RAISE EXCEPTION USING ERRCODE = '23503',
                MESSAGE = 'cash movement reversal merujuk movement asal yang tidak ada';
        END IF;

        IF original_store_id IS DISTINCT FROM NEW.store_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'cash movement: reversal harus berasal dari toko yang sama dengan movement asal';
        END IF;

        IF NEW.transaction_id <> original_transaction_id
            OR NEW.account_id <> original_account_id THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'cash movement: reversal harus merujuk transaksi dan akun yang sama dengan movement asal';
        END IF;

        IF NEW.amount <> original_amount THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'cash movement: nominal reversal harus sama dengan movement asal';
        END IF;

        IF NEW.direction = original_direction THEN
            RAISE EXCEPTION USING ERRCODE = '23514',
                MESSAGE = 'cash movement: arah reversal harus berlawanan dengan movement asal';
        END IF;
    END IF;

    RETURN NEW;
END;
$$;

COMMIT;
