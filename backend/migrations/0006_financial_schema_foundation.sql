-- 0006_financial_schema_foundation.sql
-- FIN-01: fondasi schema Financial Management (kategori, akun, transaksi, cash movement).
-- Hanya schema database; workflow/API finansial berada di tiket berikutnya.

BEGIN;

-- ============================================================
-- Kategori transaksi finansial
-- ============================================================

CREATE TABLE financial_categories (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id          uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    name              text NOT NULL,
    transaction_type  text NOT NULL,
    expense_type      text,
    is_system         boolean NOT NULL DEFAULT false,
    is_active         boolean NOT NULL DEFAULT true,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT financial_categories_name_check
        CHECK (char_length(btrim(name)) BETWEEN 1 AND 100),
    CONSTRAINT financial_categories_transaction_type_check
        CHECK (transaction_type IN ('income', 'expense')),
    CONSTRAINT financial_categories_expense_type_check
        CHECK (expense_type IS NULL OR expense_type IN ('fixed', 'variable')),
    CONSTRAINT financial_categories_classification_check
        CHECK (
            (transaction_type = 'income' AND expense_type IS NULL)
            OR (transaction_type = 'expense' AND expense_type IS NOT NULL)
        ),
    CONSTRAINT financial_categories_id_store_type_key
        UNIQUE (id, store_id, transaction_type)
);

CREATE INDEX financial_categories_store_idx
    ON financial_categories (store_id, transaction_type, is_active);

CREATE TRIGGER financial_categories_set_updated_at
    BEFORE UPDATE ON financial_categories
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- ============================================================
-- Akun keuangan (sumber/penyimpanan uang milik toko)
-- ============================================================

CREATE TABLE financial_accounts (
    id                  uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id            uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    name                text NOT NULL,
    account_type        text NOT NULL,
    opening_balance     bigint NOT NULL DEFAULT 0,
    opening_balance_at  timestamptz NOT NULL DEFAULT now(),
    is_active           boolean NOT NULL DEFAULT true,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT financial_accounts_name_check
        CHECK (char_length(btrim(name)) BETWEEN 1 AND 100),
    CONSTRAINT financial_accounts_account_type_check
        CHECK (account_type IN ('cash', 'bank', 'ewallet')),
    CONSTRAINT financial_accounts_opening_balance_check
        CHECK (opening_balance >= 0),
    CONSTRAINT financial_accounts_id_store_key
        UNIQUE (id, store_id)
);

CREATE INDEX financial_accounts_store_idx
    ON financial_accounts (store_id, is_active);

CREATE TRIGGER financial_accounts_set_updated_at
    BEFORE UPDATE ON financial_accounts
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

-- ============================================================
-- Transaksi finansial (peristiwa ekonomi income/expense)
-- ============================================================

-- Composite FK order lintas-store membutuhkan unique key (id, store_id) pada orders.
ALTER TABLE orders
    ADD CONSTRAINT orders_id_store_id_key UNIQUE (id, store_id);

CREATE TABLE financial_transactions (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id          uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    category_id       uuid NOT NULL,
    created_by        uuid NOT NULL,
    transaction_type  text NOT NULL,
    source_type       text NOT NULL,
    order_id          uuid,
    amount            bigint NOT NULL,
    description       text,
    occurred_at       timestamptz NOT NULL,
    due_date          date,
    expense_type      text,
    status            text NOT NULL DEFAULT 'posted',
    voided_at         timestamptz,
    voided_by         uuid,
    void_reason       text,
    created_at        timestamptz NOT NULL DEFAULT now(),
    updated_at        timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT financial_transactions_transaction_type_check
        CHECK (transaction_type IN ('income', 'expense')),
    CONSTRAINT financial_transactions_source_type_check
        CHECK (source_type IN ('manual', 'order_completion')),
    CONSTRAINT financial_transactions_status_check
        CHECK (status IN ('posted', 'void')),
    CONSTRAINT financial_transactions_amount_check
        CHECK (amount > 0),
    CONSTRAINT financial_transactions_description_length
        CHECK (description IS NULL OR char_length(description) <= 2000),
    CONSTRAINT financial_transactions_void_reason_length
        CHECK (void_reason IS NULL OR char_length(void_reason) <= 1000),
    CONSTRAINT financial_transactions_expense_type_check
        CHECK (expense_type IS NULL OR expense_type IN ('fixed', 'variable')),
    CONSTRAINT financial_transactions_type_expense_check
        CHECK (
            (transaction_type = 'income' AND expense_type IS NULL)
            OR (transaction_type = 'expense' AND expense_type IS NOT NULL)
        ),
    CONSTRAINT financial_transactions_source_order_check
        CHECK (
            (source_type = 'manual' AND order_id IS NULL)
            OR (
                source_type = 'order_completion'
                AND transaction_type = 'income'
                AND order_id IS NOT NULL
            )
        ),
    CONSTRAINT financial_transactions_void_state_check
        CHECK (
            (
                status = 'posted'
                AND voided_at IS NULL
                AND voided_by IS NULL
                AND void_reason IS NULL
            )
            OR (
                status = 'void'
                AND voided_at IS NOT NULL
                AND voided_by IS NOT NULL
                AND void_reason IS NOT NULL
                AND char_length(btrim(void_reason)) > 0
            )
        ),
    CONSTRAINT financial_transactions_id_store_key
        UNIQUE (id, store_id),
    CONSTRAINT financial_transactions_category_fkey
        FOREIGN KEY (category_id, store_id, transaction_type)
        REFERENCES financial_categories (id, store_id, transaction_type)
        ON DELETE RESTRICT,
    CONSTRAINT financial_transactions_created_by_fkey
        FOREIGN KEY (created_by, store_id)
        REFERENCES store_members (user_id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT financial_transactions_voided_by_fkey
        FOREIGN KEY (voided_by, store_id)
        REFERENCES store_members (user_id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT financial_transactions_order_fkey
        FOREIGN KEY (order_id, store_id)
        REFERENCES orders (id, store_id)
        ON DELETE RESTRICT
);

CREATE INDEX financial_transactions_store_occurred_idx
    ON financial_transactions (store_id, occurred_at DESC);

CREATE INDEX financial_transactions_store_type_occurred_idx
    ON financial_transactions (store_id, transaction_type, occurred_at DESC);

CREATE INDEX financial_transactions_store_status_idx
    ON financial_transactions (store_id, status, occurred_at DESC);

-- Idempotensi pendapatan order: satu order hanya boleh punya satu order_completion.
CREATE UNIQUE INDEX financial_transactions_order_completion_order_key
    ON financial_transactions (order_id)
    WHERE source_type = 'order_completion';

CREATE TRIGGER financial_transactions_set_updated_at
    BEFORE UPDATE ON financial_transactions
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE FUNCTION enforce_financial_transaction_integrity() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    category_expense_type text;
    category_transaction_type text;
BEGIN
    SELECT expense_type, transaction_type
    INTO category_expense_type, category_transaction_type
    FROM financial_categories
    WHERE id = NEW.category_id AND store_id = NEW.store_id;

    IF category_transaction_type IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23503',
            MESSAGE = 'transaksi finansial merujuk kategori yang tidak ada pada toko yang sama';
    END IF;

    IF category_transaction_type IS DISTINCT FROM NEW.transaction_type THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'transaksi finansial: tipe transaksi harus sesuai dengan tipe kategori';
    END IF;

    IF NEW.transaction_type = 'expense'
        AND category_expense_type IS DISTINCT FROM NEW.expense_type THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'transaksi finansial: expense_type harus sesuai klasifikasi kategori saat transaksi dibuat';
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER financial_transactions_integrity
    BEFORE INSERT OR UPDATE OF store_id, category_id, transaction_type, expense_type
    ON financial_transactions
    FOR EACH ROW EXECUTE FUNCTION enforce_financial_transaction_integrity();

-- ============================================================
-- Cash movement (uang aktual masuk/keluar akun)
-- ============================================================

CREATE TABLE financial_cash_movements (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id        uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    transaction_id  uuid NOT NULL,
    account_id      uuid NOT NULL,
    created_by      uuid NOT NULL,
    direction       text NOT NULL,
    amount          bigint NOT NULL,
    occurred_at     timestamptz NOT NULL,
    reversal_of_id  uuid,
    created_at      timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT financial_cash_movements_direction_check
        CHECK (direction IN ('inflow', 'outflow')),
    CONSTRAINT financial_cash_movements_amount_check
        CHECK (amount > 0),
    CONSTRAINT financial_cash_movements_not_self_reversal
        CHECK (reversal_of_id IS NULL OR reversal_of_id <> id),
    CONSTRAINT financial_cash_movements_id_store_key
        UNIQUE (id, store_id),
    CONSTRAINT financial_cash_movements_transaction_fkey
        FOREIGN KEY (transaction_id, store_id)
        REFERENCES financial_transactions (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT financial_cash_movements_account_fkey
        FOREIGN KEY (account_id, store_id)
        REFERENCES financial_accounts (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT financial_cash_movements_created_by_fkey
        FOREIGN KEY (created_by, store_id)
        REFERENCES store_members (user_id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT financial_cash_movements_reversal_fkey
        FOREIGN KEY (reversal_of_id, store_id)
        REFERENCES financial_cash_movements (id, store_id)
        ON DELETE RESTRICT
);

CREATE INDEX financial_cash_movements_store_occurred_idx
    ON financial_cash_movements (store_id, occurred_at DESC);

CREATE INDEX financial_cash_movements_transaction_idx
    ON financial_cash_movements (transaction_id, occurred_at);

CREATE INDEX financial_cash_movements_account_idx
    ON financial_cash_movements (account_id, occurred_at DESC);

-- Satu movement asal hanya boleh direversal satu kali.
CREATE UNIQUE INDEX financial_cash_movements_reversal_of_key
    ON financial_cash_movements (reversal_of_id)
    WHERE reversal_of_id IS NOT NULL;

CREATE FUNCTION enforce_financial_cash_movement_integrity() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    tx_type text;
    original_transaction_id uuid;
    original_account_id uuid;
    original_direction text;
    original_amount bigint;
    original_store_id uuid;
BEGIN
    SELECT transaction_type
    INTO tx_type
    FROM financial_transactions
    WHERE id = NEW.transaction_id AND store_id = NEW.store_id;

    IF tx_type IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23503',
            MESSAGE = 'cash movement merujuk transaksi yang tidak ada pada toko yang sama';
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

CREATE TRIGGER financial_cash_movements_integrity
    BEFORE INSERT OR UPDATE OF store_id, transaction_id, account_id, direction, amount, reversal_of_id
    ON financial_cash_movements
    FOR EACH ROW EXECUTE FUNCTION enforce_financial_cash_movement_integrity();

COMMIT;
