ALTER TABLE book_accounts ADD COLUMN name_override TEXT CHECK(name_override IS NULL OR length(trim(name_override)) BETWEEN 1 AND 100);
PRAGMA user_version=16;
