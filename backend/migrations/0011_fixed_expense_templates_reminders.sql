-- 0011_fixed_expense_templates_reminders.sql
-- FIN-03A: template pengeluaran tetap, reminder occurrence, dan konfirmasi
-- pembayaran; ditambah sumber timezone IANA pengguna untuk evaluasi tanggal lokal.

BEGIN;

-- ============================================================
-- Timezone pengguna (keputusan produk FIN-03A opsi A)
-- ============================================================

ALTER TABLE users
    ADD COLUMN timezone text NOT NULL DEFAULT 'Asia/Jakarta',
    ADD CONSTRAINT users_timezone_check
        CHECK (char_length(btrim(timezone)) BETWEEN 1 AND 64);

CREATE FUNCTION validate_user_timezone() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = NEW.timezone) THEN
        RAISE EXCEPTION USING ERRCODE = '22023',
            MESSAGE = 'zona waktu pengguna harus berupa nama IANA yang valid';
    END IF;
    RETURN NEW;
END;
$$;

CREATE TRIGGER users_timezone_valid
    BEFORE INSERT OR UPDATE OF timezone ON users
    FOR EACH ROW EXECUTE FUNCTION validate_user_timezone();

-- ============================================================
-- Fixed expense template
-- ============================================================

ALTER TABLE financial_categories
    ADD CONSTRAINT financial_categories_id_store_key UNIQUE (id, store_id);

CREATE TABLE fixed_expense_templates (
    id                  uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id            uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    name                text NOT NULL,
    estimated_amount    bigint NOT NULL,
    expense_category_id uuid NOT NULL,
    cycle_start_date    date NOT NULL,
    frequency           text NOT NULL,
    is_active           boolean NOT NULL DEFAULT true,
    created_at          timestamptz NOT NULL DEFAULT now(),
    updated_at          timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT fixed_expense_templates_name_check
        CHECK (char_length(btrim(name)) BETWEEN 1 AND 120),
    CONSTRAINT fixed_expense_templates_estimated_amount_check
        CHECK (estimated_amount > 0),
    CONSTRAINT fixed_expense_templates_frequency_check
        CHECK (frequency IN ('weekly', 'monthly', 'yearly')),
    CONSTRAINT fixed_expense_templates_id_store_key
        UNIQUE (id, store_id),
    CONSTRAINT fixed_expense_templates_category_fkey
        FOREIGN KEY (expense_category_id, store_id)
        REFERENCES financial_categories (id, store_id)
        ON DELETE RESTRICT
);

CREATE INDEX fixed_expense_templates_store_active_idx
    ON fixed_expense_templates (store_id, is_active);

CREATE TRIGGER fixed_expense_templates_set_updated_at
    BEFORE UPDATE ON fixed_expense_templates
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE FUNCTION enforce_fixed_expense_template_category() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    category_transaction_type text;
    category_expense_type text;
    category_is_active boolean;
BEGIN
    SELECT transaction_type, expense_type, is_active
    INTO category_transaction_type, category_expense_type, category_is_active
    FROM financial_categories
    WHERE id = NEW.expense_category_id AND store_id = NEW.store_id;

    IF category_transaction_type IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23503',
            MESSAGE = 'template pengeluaran tetap merujuk kategori yang tidak ada pada toko yang sama';
    END IF;

    IF category_transaction_type <> 'expense' OR category_expense_type <> 'fixed' THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'template pengeluaran tetap wajib memakai kategori expense bertipe fixed';
    END IF;

    IF NOT category_is_active THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'kategori pengeluaran tetap yang dipilih tidak aktif';
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER fixed_expense_templates_category_integrity
    BEFORE INSERT OR UPDATE OF store_id, expense_category_id
    ON fixed_expense_templates
    FOR EACH ROW EXECUTE FUNCTION enforce_fixed_expense_template_category();

-- ============================================================
-- Fixed expense reminder (snapshot occurrence, bukan transaksi)
-- ============================================================

CREATE TABLE fixed_expense_reminders (
    id                           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    template_id                  uuid NOT NULL,
    store_id                     uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    due_date                     date NOT NULL,
    snapshot_name                text NOT NULL,
    snapshot_estimated_amount    bigint NOT NULL,
    snapshot_expense_category_id uuid NOT NULL,
    status                       text NOT NULL DEFAULT 'pending',
    actual_transaction_id        uuid,
    confirmed_at                 timestamptz,
    created_at                   timestamptz NOT NULL DEFAULT now(),
    updated_at                   timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT fixed_expense_reminders_snapshot_name_check
        CHECK (char_length(btrim(snapshot_name)) BETWEEN 1 AND 120),
    CONSTRAINT fixed_expense_reminders_snapshot_amount_check
        CHECK (snapshot_estimated_amount > 0),
    CONSTRAINT fixed_expense_reminders_status_check
        CHECK (status IN ('pending', 'overdue', 'confirmed')),
    CONSTRAINT fixed_expense_reminders_status_transaction_check
        CHECK (
            (
                status = 'confirmed'
                AND actual_transaction_id IS NOT NULL
                AND confirmed_at IS NOT NULL
            )
            OR (
                status IN ('pending', 'overdue')
                AND actual_transaction_id IS NULL
                AND confirmed_at IS NULL
            )
        ),
    CONSTRAINT fixed_expense_reminders_id_store_key
        UNIQUE (id, store_id),
    CONSTRAINT fixed_expense_reminders_template_due_key
        UNIQUE (template_id, due_date),
    CONSTRAINT fixed_expense_reminders_actual_transaction_key
        UNIQUE (actual_transaction_id),
    CONSTRAINT fixed_expense_reminders_template_fkey
        FOREIGN KEY (template_id, store_id)
        REFERENCES fixed_expense_templates (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT fixed_expense_reminders_category_fkey
        FOREIGN KEY (snapshot_expense_category_id, store_id)
        REFERENCES financial_categories (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT fixed_expense_reminders_actual_transaction_fkey
        FOREIGN KEY (actual_transaction_id, store_id)
        REFERENCES financial_transactions (id, store_id)
        ON DELETE RESTRICT
);

CREATE INDEX fixed_expense_reminders_store_status_due_idx
    ON fixed_expense_reminders (store_id, status, due_date);

CREATE INDEX fixed_expense_reminders_store_due_idx
    ON fixed_expense_reminders (store_id, due_date);

CREATE TRIGGER fixed_expense_reminders_set_updated_at
    BEFORE UPDATE ON fixed_expense_reminders
    FOR EACH ROW EXECUTE FUNCTION set_updated_at();

CREATE FUNCTION enforce_fixed_expense_reminder_category() RETURNS trigger
LANGUAGE plpgsql AS $$
DECLARE
    category_transaction_type text;
    category_expense_type text;
BEGIN
    SELECT transaction_type, expense_type
    INTO category_transaction_type, category_expense_type
    FROM financial_categories
    WHERE id = NEW.snapshot_expense_category_id AND store_id = NEW.store_id;

    IF category_transaction_type IS NULL THEN
        RAISE EXCEPTION USING ERRCODE = '23503',
            MESSAGE = 'reminder merujuk kategori yang tidak ada pada toko yang sama';
    END IF;

    IF category_transaction_type <> 'expense' OR category_expense_type <> 'fixed' THEN
        RAISE EXCEPTION USING ERRCODE = '23514',
            MESSAGE = 'reminder wajib memakai kategori expense bertipe fixed';
    END IF;

    RETURN NEW;
END;
$$;

CREATE TRIGGER fixed_expense_reminders_category_integrity
    BEFORE INSERT OR UPDATE OF store_id, snapshot_expense_category_id
    ON fixed_expense_reminders
    FOR EACH ROW EXECUTE FUNCTION enforce_fixed_expense_reminder_category();

COMMIT;
