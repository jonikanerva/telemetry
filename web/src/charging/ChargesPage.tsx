import './charging.css';
import { useState } from 'react';
import { Link } from '@tanstack/react-router';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';
import type { ChargeDetail, ChargesView } from 'telemetry-web-api-client';

import { FailureNotice } from '../battery/BatteryPage.js';
import { failureReason, statusText } from '../battery/view-state.js';
import { formatClock, formatDateTime, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { dayCounts, PeriodControls } from '../overview/OverviewPage.js';
import type { Selection } from '../overview/selection.js';
import { measured } from '../overview/view-state.js';
import { Icon } from '../shell/Icon.js';
import { toViewState } from '../view-state.js';
import { Comparison } from './Comparison.js';
import { Session } from './Session.js';
import { costLabel, duration } from './view-state.js';

export function ChargesPage({ current, today }: { readonly current: Selection; readonly today: string }) {
  const { end, days, kind } = current;
  const query = useQuery({
    queryKey: ['charges', end, days],
    queryFn: async ({ signal }) => unwrap(await api.getCharges({ end, days: dayCounts[days] }, { signal })),
  });
  const state = toViewState(query);
  const back = { end, days, ...(kind === undefined ? {} : { kind }) };
  return (
    <section className="battery overview charges" aria-labelledby="charges-heading" data-state={state.kind}>
      <div className="charge-links">
        <Link to="/" search={back} className="energy-link">
          <Icon name="previous" />
          {fi.backToOverview}
        </Link>
        <Link to="/next-charge" className="energy-link">
          <Icon name="charge" />
          {fi.plan}
        </Link>
      </div>
      <div className="report-header">
        <div>
          <h1 id="charges-heading">{fi.journalKinds.charge}</h1>
          <p role="status">
            {state.kind === 'loading'
              ? fi.chargesLoading
              : query.isFetching
                ? fi.refreshing
                : state.kind === 'data'
                  ? fi.fetchedAt(formatClock(Date.parse(state.data.generated_at)))
                  : fi.loadFailed}
          </p>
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
      {state.kind === 'unavailable' ? (
        <FailureNotice reason={failureReason(query.error)} title={fi.unavailableTitle} />
      ) : null}
      {state.kind === 'data' ? <History view={state.data} current={current} /> : null}
    </section>
  );
}

function History({ view, current }: { readonly view: ChargesView; readonly current: Selection }) {
  const [selected, select] = useState<string>();
  const items = view.sessions.toReversed();
  const choice = items.find((s) => s.event.start === selected) ?? items[0];
  return (
    <>
      {view.status === null ? null : (
        <p className="status-line" data-freshness={view.status.freshness}>
          {statusText(view.status, view.generated_at)}
        </p>
      )}
      {view.truncated ? <p className="losses">{fi.chargeCut}</p> : null}
      {view.gaps.items.length > 0 ? <p className="losses">{fi.calendarLoss(view.gaps.items.length)}</p> : null}
      {choice === undefined ? (
        <div className="notice notice-info">{fi.chargeEmpty}</div>
      ) : (
        <div className="charge-layout">
          <section className="events charge-list" aria-labelledby="charge-list-heading">
            <div className="period-heading">
              <h2 id="charge-list-heading">{fi.chargeList}</h2>
              <span>{fi.chargeCount(items.length)}</span>
            </div>
            <ol>
              {items.map((item) => (
                <li key={item.event.start}>
                  <button
                    type="button"
                    aria-pressed={item === choice}
                    aria-controls="charge-detail"
                    onClick={() => {
                      select(item.event.start);
                    }}
                  >
                    <SessionLabel item={item} />
                  </button>
                </li>
              ))}
            </ol>
          </section>
          <div id="charge-detail" className="charge-detail" key={choice.event.start}>
            {choice.mode === 'dc' && !view.truncated ? (
              <Comparison observedAt={view.generated_at} current={current} selected={choice} items={items} />
            ) : null}
            <Session item={choice} />
          </div>
        </div>
      )}
    </>
  );
}

function SessionLabel({ item }: { readonly item: ChargeDetail }) {
  const { event, mode, place } = item;
  const { soc_start_percent: start, soc_end_percent: end, energy_change_kwh: gain } = event.values;
  return (
    <>
      <span className="charge-row">
        <b className="charge-mode" data-mode={mode}>
          {fi.chargeModes[mode]}
        </b>
        <b>{fi.chargePlaces[place]}</b>
        <strong>{measured(gain, 'kWh', true)}</strong>
      </span>
      <span className="charge-row">
        <span>{formatDateTime(Date.parse(event.start))}</span>
        <span>{duration(item)}</span>
      </span>
      {start !== null && end !== null ? (
        <span className="charge-row charge-level">
          <svg viewBox="0 0 100 5" preserveAspectRatio="none" aria-hidden="true">
            <rect width="100" height="5" />
            <rect width={start.value} height="5" />
            <rect x={Math.min(start.value, end.value)} width={Math.abs(start.value - end.value)} height="5" />
          </svg>
          {fi.socChange(formatNumber(start.value), formatNumber(end.value))}
        </span>
      ) : null}
      {item.cost.state === 'estimate' ? <b className="charge-price">{costLabel(item.cost)}</b> : null}
      {event.data_loss ? <small className="day-loss">{fi.loss}</small> : null}
    </>
  );
}
