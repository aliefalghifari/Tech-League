-- 0012_financial_transaction_corrections.sql
-- FIN-04: koreksi transaksi finansial (void/reversal) dan koreksi harga order
-- dengan histori koreksi serta cash adjustment aktual.
--
-- Perubahan index order_completion: baris historis berstatus void tetap
-- disimpan, sedangkan maksimal satu baris pengganti berstatus posted per order.

BEGIN;

DROP INDEX financial_transactions_order_completion_order_key;

CREATE UNIQUE INDEX financial_transactions_order_completion_posted_order_key
    ON financial_transactions (order_id)
    WHERE source_type = 'order_completion' AND status = 'posted';

-- Dibutuhkan agar histori item koreksi dapat merujuk item pesanan yang sama.
ALTER TABLE order_items
    ADD CONSTRAINT order_items_id_order_id_key UNIQUE (id, order_id);

CREATE TABLE order_financial_corrections (
    id                          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    store_id                    uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    order_id                    uuid NOT NULL,
    voided_transaction_id       uuid NOT NULL,
    replacement_transaction_id  uuid NOT NULL,
    reason                      text NOT NULL,
    old_total_amount            bigint NOT NULL,
    new_total_amount            bigint NOT NULL,
    created_by                  uuid NOT NULL,
    created_at                  timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT order_financial_corrections_reason_check
        CHECK (char_length(btrim(reason)) BETWEEN 1 AND 1000),
    CONSTRAINT order_financial_corrections_amounts_check
        CHECK (old_total_amount >= 0 AND new_total_amount >= 0),
    CONSTRAINT order_financial_corrections_distinct_transactions_check
        CHECK (voided_transaction_id <> replacement_transaction_id),
    CONSTRAINT order_financial_corrections_id_store_key
        UNIQUE (id, store_id),
    CONSTRAINT order_financial_corrections_id_order_store_key
        UNIQUE (id, order_id, store_id),
    CONSTRAINT order_financial_corrections_voided_key
        UNIQUE (voided_transaction_id),
    CONSTRAINT order_financial_corrections_replacement_key
        UNIQUE (replacement_transaction_id),
    CONSTRAINT order_financial_corrections_order_fkey
        FOREIGN KEY (order_id, store_id)
        REFERENCES orders (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT order_financial_corrections_voided_transaction_fkey
        FOREIGN KEY (voided_transaction_id, store_id)
        REFERENCES financial_transactions (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT order_financial_corrections_replacement_transaction_fkey
        FOREIGN KEY (replacement_transaction_id, store_id)
        REFERENCES financial_transactions (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT order_financial_corrections_created_by_fkey
        FOREIGN KEY (created_by, store_id)
        REFERENCES store_members (user_id, store_id)
        ON DELETE RESTRICT
);

CREATE INDEX order_financial_corrections_store_order_idx
    ON order_financial_corrections (store_id, order_id, created_at DESC);

CREATE TABLE order_financial_correction_items (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    correction_id   uuid NOT NULL,
    store_id        uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    order_id        uuid NOT NULL,
    order_item_id   uuid NOT NULL,
    quantity        integer NOT NULL,
    old_unit_price  bigint NOT NULL,
    new_unit_price  bigint NOT NULL,
    created_at      timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT order_financial_correction_items_quantity_check
        CHECK (quantity > 0),
    CONSTRAINT order_financial_correction_items_prices_check
        CHECK (old_unit_price >= 0 AND new_unit_price >= 0),
    CONSTRAINT order_financial_correction_items_item_key
        UNIQUE (correction_id, order_item_id),
    CONSTRAINT order_financial_correction_items_correction_fkey
        FOREIGN KEY (correction_id, order_id, store_id)
        REFERENCES order_financial_corrections (id, order_id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT order_financial_correction_items_order_item_fkey
        FOREIGN KEY (order_item_id, order_id)
        REFERENCES order_items (id, order_id)
        ON DELETE RESTRICT
);

CREATE INDEX order_financial_correction_items_store_idx
    ON order_financial_correction_items (store_id, correction_id);

CREATE TABLE order_financial_cash_adjustments (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    correction_id    uuid NOT NULL,
    store_id         uuid NOT NULL REFERENCES stores (id) ON DELETE RESTRICT,
    account_id       uuid NOT NULL,
    adjustment_type  text NOT NULL,
    amount           bigint NOT NULL,
    occurred_at      timestamptz NOT NULL,
    created_by       uuid NOT NULL,
    created_at       timestamptz NOT NULL DEFAULT now(),
    CONSTRAINT order_financial_cash_adjustments_type_check
        CHECK (adjustment_type IN ('refund', 'additional_receipt')),
    CONSTRAINT order_financial_cash_adjustments_amount_check
        CHECK (amount > 0),
    CONSTRAINT order_financial_cash_adjustments_correction_key
        UNIQUE (correction_id),
    CONSTRAINT order_financial_cash_adjustments_correction_fkey
        FOREIGN KEY (correction_id, store_id)
        REFERENCES order_financial_corrections (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT order_financial_cash_adjustments_account_fkey
        FOREIGN KEY (account_id, store_id)
        REFERENCES financial_accounts (id, store_id)
        ON DELETE RESTRICT,
    CONSTRAINT order_financial_cash_adjustments_created_by_fkey
        FOREIGN KEY (created_by, store_id)
        REFERENCES store_members (user_id, store_id)
        ON DELETE RESTRICT
);

CREATE INDEX order_financial_cash_adjustments_store_idx
    ON order_financial_cash_adjustments (store_id, created_at DESC);

COMMIT;
