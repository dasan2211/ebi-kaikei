CREATE TABLE assisted_import_receipts (
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL,
    request_hash TEXT NOT NULL,
    entry_id TEXT NOT NULL REFERENCES journal_entries(id) ON DELETE CASCADE,
    attachment_count INTEGER NOT NULL DEFAULT 0 CHECK (attachment_count >= 0),
    created_at TEXT NOT NULL,
    PRIMARY KEY (book_id, source_id)
) STRICT;

CREATE INDEX idx_assisted_import_receipts_entry ON assisted_import_receipts(entry_id);

PRAGMA user_version = 18;
