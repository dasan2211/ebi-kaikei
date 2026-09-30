CREATE TABLE fixed_asset_depreciations_new (
    id TEXT PRIMARY KEY,
    asset_id TEXT NOT NULL REFERENCES fixed_assets(id) ON DELETE CASCADE,
    fiscal_year INTEGER NOT NULL CHECK (fiscal_year BETWEEN 1900 AND 9999),
    amount_minor INTEGER NOT NULL CHECK (amount_minor > 0),
    journal_entry_id TEXT NOT NULL UNIQUE REFERENCES journal_entries(id),
    created_at TEXT NOT NULL
) STRICT;
INSERT INTO fixed_asset_depreciations_new SELECT * FROM fixed_asset_depreciations;
DROP TABLE fixed_asset_depreciations;
ALTER TABLE fixed_asset_depreciations_new RENAME TO fixed_asset_depreciations;
CREATE INDEX idx_fixed_asset_depreciations_asset_year ON fixed_asset_depreciations(asset_id, fiscal_year);

CREATE TABLE inventory_counts_new (
    id TEXT PRIMARY KEY,
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    fiscal_year INTEGER NOT NULL CHECK (fiscal_year BETWEEN 1900 AND 9999),
    count_date TEXT NOT NULL CHECK (length(count_date) = 10),
    beginning_inventory_minor INTEGER NOT NULL CHECK (beginning_inventory_minor >= 0),
    ending_inventory_minor INTEGER NOT NULL CHECK (ending_inventory_minor >= 0),
    journal_entry_id TEXT NOT NULL UNIQUE REFERENCES journal_entries(id),
    created_at TEXT NOT NULL
) STRICT;
INSERT INTO inventory_counts_new SELECT * FROM inventory_counts;
DROP TABLE inventory_counts;
ALTER TABLE inventory_counts_new RENAME TO inventory_counts;
CREATE INDEX idx_inventory_counts_book_year ON inventory_counts(book_id, fiscal_year DESC);
PRAGMA user_version = 15;
