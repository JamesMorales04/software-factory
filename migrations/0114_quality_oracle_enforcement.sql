-- Bind immutable quality receipts to the frozen acceptance oracle digest.
-- Legacy receipts keep an empty digest until a new Oracle-bound receipt is
-- recorded. Semantic review is always enabled: retain the settings column for
-- migration compatibility but enable any existing legacy row.
ALTER TABLE quality_receipts ADD COLUMN oracle_digest TEXT NOT NULL DEFAULT '';
UPDATE factory_settings
SET semantic_review_enabled = 1,
    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ','now')
WHERE semantic_review_enabled = 0;
