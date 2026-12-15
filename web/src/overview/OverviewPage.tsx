import '../battery/battery.css';
import '../consumption/consumption.css';
import './overview.css';

import { useQuery } from '@tanstack/react-query';
import { Link, useNavigate } from '@tanstack/react-router';
import { useRef } from 'react';
import { api, unwrap } from 'telemetry-web-api-client';
import type { CalendarView } from 'telemetry-web-api-client';

import { Comparison } from '../comparison/Comparison.js';
import { FailureNotice } from '../battery/BatteryPage.js';
import { formatClock, formatDate, formatDayMonth, formatDateTime, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Icon } from '../shell/Icon.js';
import { DayView } from './DayView.js';
import { Journal } from './Journal.js';
import { DayRows } from './DayRows.js';
import type { Selection } from './selection.js';
import { CarPanel, Totals } from './Summary.js';
import { hasHistory, overviewState, refreshStatus } from './view-state.js';

type SelectionProps = { readonly current: Selection; readonly today: string };
export const dayCounts = { 1: '1', 7: '7', 30: '30' } as const;

export function OverviewPage({ current, today }: SelectionProps) {
  const { end, days } = current;
  const query = useQuery({
    queryKey: ['calendar', end, days],
    queryFn: async ({ signal }) => unwrap(await api.getCalendar({ end, days: dayCounts[days] }, { signal })),
  });
  const state = overviewState(query);
  return (
    <section className="battery overview" aria-labelledby="overview-title" data-state={state.kind}>
      <div className="report-header">
        <div>
          <h1 id="overview-title">{fi.overview}</h1>
          <p role="status">{refreshStatus(state, query.isFetching)}</p>
        </div>
        <PeriodControls
          current={current}
          today={today}
          fetching={query.isFetching}
          refresh={() => {
            void query.refetch();
          }}
        />
      </div>
      {state.kind === 'loading' ? <div className="chart-placeholder overview-placeholder" aria-hidden="true" /> : null}
      {state.kind === 'unavailable' || state.kind === 'stale_usable' ? (
        <FailureNotice
          reason={state.reason}
          title={state.kind === 'unavailable' ? fi.unavailableTitle : fi.staleUsableTitle}
        />
      ) : null}
      {'view' in state ? <OverviewData view={state.view} current={current} /> : null}
    </section>
  );
}

export function PeriodControls({
  current,
  today,
  fetching,
  refresh,
}: SelectionProps & { readonly fetching: boolean; readonly refresh: () => void }) {
  return (
    <div className="report-controls">
      <nav className="range-selector" aria-label={fi.rangeLabel}>
        <ul>
          {([1, 7, 30] as const).map((count) => (
            <li key={count}>
              <Link to="/" search={{ ...current, days: count }} className="range-link">
                {fi.calendarDays[count]}
              </Link>
            </li>
          ))}
        </ul>
      </nav>
      <DateSelector current={current} today={today} />
      <button
        type="button"
        className="refresh"
        aria-label={fi.refresh}
        aria-disabled={fetching || undefined}
        onClick={() => {
          if (!fetching) refresh();
        }}
      >
        <Icon name="refresh" />
      </button>
    </div>
  );
}

export function DateSelector({ current, today }: SelectionProps) {
  const navigate = useNavigate({ from: '/' });
  const input = useRef<HTMLInputElement>(null);
  const choose = (end: string) => {
    if (end !== '' && end <= today && end !== current.end) void navigate({ search: { ...current, end } });
  };
  const step = (direction: number) => {
    const field = input.current;
    if (field !== null) {
      // The native date control moves in calendar days, including leap days.
      field.value = current.end;
      field.stepUp(direction);
      choose(field.value);
    }
  };
  return (
    <div className="date-selector">
      <button
        type="button"
        aria-label={fi.previousDate}
        onClick={() => {
          step(-1);
        }}
      >
        <Icon name="previous" />
      </button>
      <input
        type="date"
        ref={input}
        aria-label={fi.periodEnd}
        max={today}
        value={current.end}
        onChange={(event) => {
          choose(event.currentTarget.value);
        }}
      />
      <button
        type="button"
        aria-label={fi.nextDate}
        disabled={current.end >= today}
        onClick={() => {
          step(1);
        }}
      >
        <Icon name="next" />
      </button>
    </div>
  );
}

function OverviewData({ view, current }: { readonly view: CalendarView; readonly current: Selection }) {
  const last = view.days.at(-1);
  const single = view.days.length === 1;
  const cut = view.journal.truncated || view.gaps.truncated || Object.values(view.signals).some((s) => s.truncated);
  const soc = view.signals.soc_percent.as_of;
  return (
    <>
      <CarPanel view={view} />
      <div className="period-heading">
        <h2>
          {single ? null : formatDayMonth(Date.parse(view.from)) + '–'}
          {formatDate(Date.parse(last?.from ?? view.from))}
          {last?.partial === true ? fi.through(formatClock(Date.parse(view.to))) : null}
        </h2>
        {last?.partial === false && soc !== null && soc.value !== null ? (
          <span>{fi.historicSoc(formatNumber(soc.value), formatDateTime(Date.parse(soc.created_at)))}</span>
        ) : null}
        <div className="overview-links">
          <Link className="energy-link" to="/" search={{ ...current, view: 'tad' }}>
            <Icon name="car" />
            {fi.tad.link}
            <Icon name="next" />
          </Link>
          <Link className="energy-link" to="/" search={{ ...current, view: 'charges' }}>
            <Icon name="charge" />
            {fi.journalKinds.charge}
            <Icon name="next" />
          </Link>
          <Link className="energy-link" to="/" search={{ ...current, view: 'energy' }}>
            <Icon name="charge" />
            {fi.sinceCharge}
            <Icon name="next" />
          </Link>
        </div>
      </div>
      {cut ? <p className="losses">{fi.calendarTruncated}</p> : null}
      {view.gaps.items.length > 0 ? <p className="losses">{fi.calendarLoss(view.gaps.items.length)}</p> : null}
      {view.signals.soc_percent.history.some((sample) => sample.value === null) ? (
        <p className="losses">{fi.invalidSoc}</p>
      ) : null}
      {!hasHistory(view) ? <div className="notice notice-info">{fi.emptyHistory}</div> : null}
      <Totals view={view} />
      {single && last !== undefined ? (
        <DayView view={view} day={last} kind={current.kind} />
      ) : (
        <DayRows view={view} current={current} />
      )}
      <Comparison
        key={'comparison-' + view.from + String(current.days)}
        events={view.journal.items}
        end={current.end}
        days={dayCounts[current.days]}
      />
      <Journal key={view.from + String(current.days)} view={view} current={current} />
    </>
  );
}
