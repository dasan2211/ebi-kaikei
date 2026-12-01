CREATE INDEX idx_entries_book_csv_source_id
    ON journal_entries(book_id, source_id)
    WHERE source_type = 'csv_import';

CREATE INDEX idx_entries_book_assisted_source_id
    ON journal_entries(book_id, source_id)
    WHERE source_type = 'assisted_import';

DROP INDEX IF EXISTS idx_lines_entry;

PRAGMA user_version = 19;
