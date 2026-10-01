CREATE TABLE accounting_periods (
    book_id TEXT NOT NULL REFERENCES books(id) ON DELETE CASCADE,
    fiscal_year INTEGER NOT NULL CHECK (fiscal_year BETWEEN 1900 AND 9999),
    is_closed INTEGER NOT NULL DEFAULT 0 CHECK (is_closed IN (0, 1)),
    updated_at TEXT NOT NULL,
    PRIMARY KEY (book_id, fiscal_year)
) STRICT;

CREATE TRIGGER journal_entries_validate_date_insert
BEFORE INSERT ON journal_entries
WHEN length(NEW.transaction_date) != 10
  OR NEW.transaction_date NOT GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
  OR CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) NOT BETWEEN 1900 AND 9999
  OR CAST(substr(NEW.transaction_date, 6, 2) AS INTEGER) NOT BETWEEN 1 AND 12
  OR CAST(substr(NEW.transaction_date, 9, 2) AS INTEGER) < 1
  OR CAST(substr(NEW.transaction_date, 9, 2) AS INTEGER) > CASE CAST(substr(NEW.transaction_date, 6, 2) AS INTEGER)
       WHEN 2 THEN CASE
           WHEN CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) % 400 = 0
             OR (CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) % 4 = 0
                 AND CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) % 100 != 0)
           THEN 29 ELSE 28 END
       WHEN 4 THEN 30 WHEN 6 THEN 30 WHEN 9 THEN 30 WHEN 11 THEN 30
       ELSE 31
     END
BEGIN
    SELECT RAISE(ABORT, 'Invalid transaction date (use YYYY-MM-DD from 1900 to 9999)');
END;

CREATE TRIGGER journal_entries_validate_date_update
BEFORE UPDATE ON journal_entries
WHEN length(NEW.transaction_date) != 10
  OR NEW.transaction_date NOT GLOB '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]'
  OR CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) NOT BETWEEN 1900 AND 9999
  OR CAST(substr(NEW.transaction_date, 6, 2) AS INTEGER) NOT BETWEEN 1 AND 12
  OR CAST(substr(NEW.transaction_date, 9, 2) AS INTEGER) < 1
  OR CAST(substr(NEW.transaction_date, 9, 2) AS INTEGER) > CASE CAST(substr(NEW.transaction_date, 6, 2) AS INTEGER)
       WHEN 2 THEN CASE
           WHEN CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) % 400 = 0
             OR (CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) % 4 = 0
                 AND CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER) % 100 != 0)
           THEN 29 ELSE 28 END
       WHEN 4 THEN 30 WHEN 6 THEN 30 WHEN 9 THEN 30 WHEN 11 THEN 30
       ELSE 31
     END
BEGIN
    SELECT RAISE(ABORT, 'Invalid transaction date (use YYYY-MM-DD from 1900 to 9999)');
END;

CREATE TRIGGER journal_entries_require_open_period_insert
BEFORE INSERT ON journal_entries
WHEN EXISTS (
    SELECT 1 FROM accounting_periods p
    WHERE p.book_id = NEW.book_id
      AND p.fiscal_year = CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER)
      AND p.is_closed = 1
)
BEGIN
    SELECT RAISE(ABORT, 'Accounting period is closed');
END;

CREATE TRIGGER journal_entries_require_open_period_update
BEFORE UPDATE ON journal_entries
WHEN EXISTS (
    SELECT 1 FROM accounting_periods p
    WHERE p.book_id = OLD.book_id
      AND p.fiscal_year = CAST(substr(OLD.transaction_date, 1, 4) AS INTEGER)
      AND p.is_closed = 1
)
OR EXISTS (
    SELECT 1 FROM accounting_periods p
    WHERE p.book_id = NEW.book_id
      AND p.fiscal_year = CAST(substr(NEW.transaction_date, 1, 4) AS INTEGER)
      AND p.is_closed = 1
)
BEGIN
    SELECT RAISE(ABORT, 'Accounting period is closed');
END;

CREATE TRIGGER journal_entries_require_open_period_delete
BEFORE DELETE ON journal_entries
WHEN EXISTS (
    SELECT 1 FROM accounting_periods p
    WHERE p.book_id = OLD.book_id
      AND p.fiscal_year = CAST(substr(OLD.transaction_date, 1, 4) AS INTEGER)
      AND p.is_closed = 1
)
BEGIN
    SELECT RAISE(ABORT, 'Accounting period is closed');
END;

CREATE TRIGGER journal_lines_require_open_period_insert
BEFORE INSERT ON journal_lines
WHEN EXISTS (
    SELECT 1
    FROM journal_entries je
    JOIN accounting_periods p
      ON p.book_id = je.book_id
     AND p.fiscal_year = CAST(substr(je.transaction_date, 1, 4) AS INTEGER)
    WHERE je.id = NEW.entry_id AND p.is_closed = 1
)
BEGIN
    SELECT RAISE(ABORT, 'Accounting period is closed');
END;

CREATE TRIGGER journal_lines_require_open_period_update
BEFORE UPDATE ON journal_lines
WHEN EXISTS (
    SELECT 1
    FROM journal_entries je
    JOIN accounting_periods p
      ON p.book_id = je.book_id
     AND p.fiscal_year = CAST(substr(je.transaction_date, 1, 4) AS INTEGER)
    WHERE je.id = OLD.entry_id AND p.is_closed = 1
)
OR EXISTS (
    SELECT 1
    FROM journal_entries je
    JOIN accounting_periods p
      ON p.book_id = je.book_id
     AND p.fiscal_year = CAST(substr(je.transaction_date, 1, 4) AS INTEGER)
    WHERE je.id = NEW.entry_id AND p.is_closed = 1
)
BEGIN
    SELECT RAISE(ABORT, 'Accounting period is closed');
END;

CREATE TRIGGER journal_lines_require_open_period_delete
BEFORE DELETE ON journal_lines
WHEN EXISTS (
    SELECT 1
    FROM journal_entries je
    JOIN accounting_periods p
      ON p.book_id = je.book_id
     AND p.fiscal_year = CAST(substr(je.transaction_date, 1, 4) AS INTEGER)
    WHERE je.id = OLD.entry_id AND p.is_closed = 1
)
BEGIN
    SELECT RAISE(ABORT, 'Accounting period is closed');
END;

DROP TRIGGER journal_lines_require_book_account;
CREATE TRIGGER journal_lines_require_book_account
BEFORE INSERT ON journal_lines
WHEN NOT EXISTS (
    SELECT 1
    FROM accounts a
    INNER JOIN book_accounts ba ON ba.account_id = a.id
    INNER JOIN journal_entries je ON je.id = NEW.entry_id
    WHERE ba.book_id = je.book_id
      AND ba.account_id = NEW.account_id
      AND ba.is_active = 1
      AND a.is_active = 1
)
AND NOT EXISTS (
    SELECT 1
    FROM journal_entries reversal
    INNER JOIN journal_entries original
      ON original.id = reversal.reversal_of_entry_id
    INNER JOIN journal_lines original_line
      ON original_line.entry_id = original.id
    WHERE reversal.id = NEW.entry_id
      AND reversal.status = 'posted'
      AND reversal.source_type = 'correction_reversal'
      AND reversal.source_id = original.id
      AND reversal.transaction_date = original.transaction_date
      AND original.status = 'reversed'
      AND original.book_id = reversal.book_id
      AND original_line.line_number = NEW.line_number
      AND original_line.account_id = NEW.account_id
      AND original_line.amount_minor = NEW.amount_minor
      AND original_line.side != NEW.side
      AND original_line.memo IS NEW.memo
      AND original_line.tax_code_id IS NEW.tax_code_id
      AND NOT EXISTS (
          SELECT 1 FROM journal_entries prior_reversal
          WHERE prior_reversal.reversal_of_entry_id = original.id
            AND prior_reversal.source_type = 'correction_reversal'
            AND prior_reversal.id != reversal.id
      )
)
BEGIN
    SELECT RAISE(ABORT, 'account is not enabled for this book');
END;

DROP TRIGGER journal_lines_validate_tax_code;
CREATE TRIGGER journal_lines_validate_tax_code
BEFORE INSERT ON journal_lines
WHEN NEW.tax_code_id IS NOT NULL
AND NOT EXISTS (
    SELECT 1
    FROM tax_codes tc
    INNER JOIN journal_entries je ON je.id = NEW.entry_id
    WHERE tc.id = NEW.tax_code_id
      AND tc.is_active = 1
      AND tc.valid_from <= je.transaction_date
      AND (tc.valid_to IS NULL OR tc.valid_to >= je.transaction_date)
)
AND NOT EXISTS (
    SELECT 1
    FROM journal_entries reversal
    INNER JOIN journal_entries original
      ON original.id = reversal.reversal_of_entry_id
    INNER JOIN journal_lines original_line
      ON original_line.entry_id = original.id
    INNER JOIN tax_codes tc ON tc.id = NEW.tax_code_id
    WHERE reversal.id = NEW.entry_id
      AND reversal.status = 'posted'
      AND reversal.source_type = 'correction_reversal'
      AND reversal.source_id = original.id
      AND reversal.transaction_date = original.transaction_date
      AND original.status = 'reversed'
      AND original.book_id = reversal.book_id
      AND original_line.line_number = NEW.line_number
      AND original_line.account_id = NEW.account_id
      AND original_line.amount_minor = NEW.amount_minor
      AND original_line.side != NEW.side
      AND original_line.memo IS NEW.memo
      AND original_line.tax_code_id = NEW.tax_code_id
      AND tc.valid_from <= original.transaction_date
      AND (tc.valid_to IS NULL OR tc.valid_to >= original.transaction_date)
      AND NOT EXISTS (
          SELECT 1 FROM journal_entries prior_reversal
          WHERE prior_reversal.reversal_of_entry_id = original.id
            AND prior_reversal.source_type = 'correction_reversal'
            AND prior_reversal.id != reversal.id
      )
)
BEGIN
    SELECT RAISE(ABORT, 'tax code is not effective on the transaction date');
END;

PRAGMA user_version = 17;
