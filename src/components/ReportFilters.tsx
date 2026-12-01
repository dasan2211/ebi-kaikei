import { useEffect, useRef } from "react";
import { useI18n } from "../i18n/context";
import type { JournalEntryStatus } from "../types/reports";

export type ReportFilterValue = {
  startDate: string;
  endDate: string;
  status: "" | JournalEntryStatus;
  query: string;
};

type Props = {
  value: ReportFilterValue;
  onChange: (value: ReportFilterValue) => void;
  onSearchSettled: (query: string) => void;
};

const SEARCH_DEBOUNCE_MS = 300;

export function ReportFilters({ value, onChange, onSearchSettled }: Props) {
  const { t } = useI18n();
  const searchTimer = useRef<number | undefined>(undefined);
  const isComposing = useRef(false);
  const scheduledQuery = useRef<string | null>(null);
  const previousPropQuery = useRef(value.query);

  useEffect(() => {
    if (value.query === previousPropQuery.current) return;
    previousPropQuery.current = value.query;
    if (scheduledQuery.current !== null && value.query !== scheduledQuery.current) {
      window.clearTimeout(searchTimer.current);
      searchTimer.current = undefined;
      scheduledQuery.current = null;
    }
  }, [value.query]);

  useEffect(() => () => window.clearTimeout(searchTimer.current), []);

  function clearSearchTimer() {
    window.clearTimeout(searchTimer.current);
    searchTimer.current = undefined;
    scheduledQuery.current = null;
  }

  function settleSearch(query: string) {
    clearSearchTimer();
    onSearchSettled(query);
  }

  function scheduleSearch(query: string) {
    window.clearTimeout(searchTimer.current);
    scheduledQuery.current = query;
    searchTimer.current = window.setTimeout(() => {
      searchTimer.current = undefined;
      scheduledQuery.current = null;
      if (!isComposing.current) onSearchSettled(query);
    }, SEARCH_DEBOUNCE_MS);
  }

  function updateOtherFilter(patch: Partial<ReportFilterValue>) {
    onChange({ ...value, ...patch });
    settleSearch(value.query);
  }

  return (
    <div className="report-filters">
      <label className="report-search-field">
        <span>{t("reports.filters.search")}</span>
        <input
          type="search"
          value={value.query}
          maxLength={100}
          placeholder={t("reports.filters.search_placeholder")}
          onChange={(event) => {
            const query = event.target.value;
            onChange({ ...value, query });
            if (!isComposing.current) scheduleSearch(query);
          }}
          onCompositionStart={() => {
            isComposing.current = true;
            clearSearchTimer();
          }}
          onCompositionEnd={(event) => {
            const query = event.currentTarget.value;
            isComposing.current = false;
            onChange({ ...value, query });
            scheduleSearch(query);
          }}
          onBlur={(event) => {
            if (!isComposing.current) settleSearch(event.currentTarget.value);
          }}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !isComposing.current) settleSearch(value.query);
          }}
        />
      </label>
      <label>
        <span>{t("reports.filters.start_date")}</span>
        <input type="date" value={value.startDate} onChange={(event) => updateOtherFilter({ startDate: event.target.value })} />
      </label>
      <label>
        <span>{t("reports.filters.end_date")}</span>
        <input type="date" value={value.endDate} onChange={(event) => updateOtherFilter({ endDate: event.target.value })} />
      </label>
      <label>
        <span>{t("reports.filters.status")}</span>
        <select value={value.status} onChange={(event) => updateOtherFilter({ status: event.target.value as ReportFilterValue["status"] })}>
          <option value="">{t("reports.status.all")}</option>
          <option value="draft">{t("reports.status.draft")}</option>
          <option value="posted">{t("reports.status.posted")}</option>
          <option value="reversed">{t("reports.status.reversed")}</option>
        </select>
      </label>
    </div>
  );
}
