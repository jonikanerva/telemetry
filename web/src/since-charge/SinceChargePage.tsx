import './since-charge.css';

import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import { useState } from 'react';
import { api, unwrap } from 'telemetry-web-api-client';
import type { EnergyEvent, EventReading, SinceChargeView } from 'telemetry-web-api-client';

import { FailureNotice } from '../battery/BatteryPage.js';
import { failureReason, statusText } from '../battery/view-state.js';
import { formatClock, formatDate, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { DriveInspection } from '../inspection/DriveInspection.js';
import { DateSelector } from '../overview/OverviewPage.js';
import type { Selection } from '../overview/selection.js';
import { measured, preciseClock } from '../overview/view-state.js';
import { Icon } from '../shell/Icon.js';
import { toViewState } from '../view-state.js';
import { coverage, driveNote, groups, periodNote } from './view-state.js';
import type { Group } from './view-state.js';

type Props = { readonly view: SinceChargeView };

function stamp(at: string): string {
  const ms = Date.parse(at);
  return fi.journalTime(formatDate(ms), preciseClock.format(ms));
}

export function SinceChargePage({ current, today }: { readonly current: Selection; readonly today: string }) {
  const { end, days, kind } = current;
  const query = useQuery({
    queryKey: ['since-charge', end],
    queryFn: async ({ signal }) => unwrap(await api.getSinceCharge(end, { signal })),
  });
  const state = toViewState(query);
  const back = { end, days, ...(kind === undefined ? {} : { kind }) };
  return (
    <section className="battery overview energy-page" aria-labelledby="energy-title" data-state={state.kind}>
      <Link to="/" search={back} className="energy-link">
        <Icon name="previous" />
        {fi.backToOverview}
      </Link>
      <div className="report-header">
        <div>
          <h1 id="energy-title">{fi.sinceCharge}</h1>
          <p role="status">
            {state.kind === 'loading'
              ? fi.energyLoading
              : query.isFetching
                ? fi.refreshing
                : state.kind === 'data'
                  ? fi.fetchedAt(formatClock(Date.parse(state.data.generated_at)))
                  : fi.loadFailed}
          </p>
        </div>
        <div className="report-controls">
          <DateSelector current={current} today={today} />
          <button
            type="button"
            className="refresh"
            aria-label={fi.refresh}
            aria-disabled={query.isFetching || undefined}
            onClick={() => {
              if (!query.isFetching) void query.refetch();
            }}
          >
            <Icon name="refresh" />
          </button>
        </div>
      </div>
      {state.kind === 'loading' ? <div className="chart-placeholder overview-placeholder" aria-hidden="true" /> : null}
      {state.kind === 'unavailable' ? (
        <FailureNotice reason={failureReason(query.error)} title={fi.unavailableTitle} />
      ) : null}
      {state.kind === 'data' ? <EnergyReport key={end} view={state.data} /> : null}
    </section>
  );
}

function EnergyReport({ view }: Props) {
  const note = periodNote(view);
  const charge = view.charge;
  return (
    <>
      {view.status === null ? null : (
        <p className="status-line" data-freshness={view.status.freshness}>
          {statusText(view.status, view.generated_at)}
        </p>
      )}
      {view.truncated ? <p className="losses">{fi.calendarTruncated}</p> : null}
      {view.gaps.items.length > 0 ? <p className="losses">{fi.calendarLoss(view.gaps.items.length)}</p> : null}
      {note === null ? null : <div className="notice notice-info">{note}</div>}
      {charge !== null && (view.net_kwh !== null || view.drives.length > 0) ? <Breakdown view={view} /> : null}
      {charge === null ? null : (
        <section className="events daily-events" aria-labelledby="energy-limits">
          <div className="period-heading">
            <h2 id="energy-limits">{fi.energyLimits}</h2>
            {charge.state === 'in_progress' ? null : <span>{fi.energyCount(view.reading_count)}</span>}
          </div>
          <dl className="journal-values">
            <div>
              <dt>{fi.chargeStarted}</dt>
              <dd>{stamp(charge.start)}</dd>
            </div>
            <div>
              <dt>{fi.chargeEnded}</dt>
              <dd>
                {charge.end === null
                  ? charge.state === 'in_progress'
                    ? fi.journalOpen
                    : fi.journalMissing
                  : stamp(charge.end)}
              </dd>
            </div>
            {charge.state === 'in_progress' ? null : <Readings first={view.first} last={view.last} />}
          </dl>
          {charge.data_loss ? <p className="day-loss">{fi.loss}</p> : null}
          {charge.end === null ? null : (
            <p className="events-note">
              {charge.added_kwh === null
                ? fi.chargeUnknown
                : fi.chargeEnergy + ' · ' + measured(charge.added_kwh, 'kWh', true)}
            </p>
          )}
          {view.last === null ? null : <p className="events-note">{fi.energyBounds}</p>}
        </section>
      )}
    </>
  );
}

function Readings({ first, last }: { readonly first: EventReading | null; readonly last: EventReading | null }) {
  return (
    <>
      {(
        [
          [fi.energyFirst, first],
          [fi.energyLast, last],
        ] as const
      ).map(([label, reading]) => (
        <div key={label}>
          <dt>{label}</dt>
          <dd>
            {reading === null ? (
              fi.notYet
            ) : (
              <>
                {measured(reading.value, 'kWh')}
                <small>{stamp(reading.at)}</small>
              </>
            )}
          </dd>
        </div>
      ))}
    </>
  );
}

// Only net losses can share one proportional bar. Opposing signs stay
// visible as signed numbers without suggesting parts of a whole.
function LossBar({ view }: Props) {
  const net = view.net_kwh;
  const drive = view.drive_kwh ?? 0;
  const parked = view.parking_kwh ?? 0;
  const other = view.unassigned_kwh ?? 0;
  if (net === null || net >= 0 || drive > 0 || parked > 0 || other > 0) return null;
  return (
    <svg className="energy-bar" viewBox="0 0 100 1" preserveAspectRatio="none" aria-hidden="true">
      <rect className="energy-drives" width={(100 * drive) / net} height="1" />
      <rect className="energy-parking" x={(100 * drive) / net} width={(100 * parked) / net} height="1" />
      <rect className="energy-unassigned" x={(100 * (drive + parked)) / net} width={(100 * other) / net} height="1" />
    </svg>
  );
}

function Breakdown({ view }: Props) {
  const [selected, select] = useState<Group>('drives');
  const sums = { drives: view.drive_kwh, parking: view.parking_kwh, unassigned: view.unassigned_kwh };
  const items = view[selected];
  const before = view.drives.some((d) => d.included && d.before_departure);
  return (
    <>
      <section className="events energy-summary" aria-labelledby="energy-net">
        <div className="period-heading">
          <div>
            <h2 id="energy-net">{fi.energyNet}</h2>
            <strong>{measured(view.net_kwh, 'kWh', true)}</strong>
          </div>
          {view.first === null || view.last === null ? null : (
            <div className="energy-window">
              <b>
                {formatNumber(view.first.value, 2)} → {measured(view.last.value, 'kWh')}
              </b>
              <div>
                <span>{stamp(view.first.at)}</span> – <span>{stamp(view.last.at)}</span>
              </div>
            </div>
          )}
        </div>
        <LossBar view={view} />
        <div className="energy-groups" role="group" aria-label={fi.energyGroupLabel}>
          {groups.map((group) => (
            <button
              type="button"
              key={group}
              className={'energy-' + group}
              aria-controls="energy-events"
              aria-pressed={selected === group}
              onClick={() => {
                select(group);
              }}
            >
              <span>{fi.energyGroups[group]}</span>
              <b>{measured(sums[group], 'kWh', true)}</b>
              <small>{coverage(view, group)}</small>
            </button>
          ))}
        </div>
        {before ? <p>{fi.energyBeforeTotal}</p> : null}
        <p className="events-note">
          {fi.energyHelp} {fi.journalSign}
        </p>
      </section>
      <section className="events daily-events energy-events" id="energy-events" aria-labelledby="group-title">
        <div className="period-heading">
          <h2 id="group-title">{fi.energyGroups[selected]}</h2>
          {selected === 'drives' && view.covered_km !== null && view.wh_per_km !== null ? (
            <b>
              {fi.coveredDistance(measured(view.covered_km, 'km'))} · {formatNumber(view.wh_per_km, 0)} Wh/km
            </b>
          ) : null}
        </div>
        <p className="events-note">
          {selected === 'drives' ? fi.energyRules : selected === 'parking' ? fi.energyParking : fi.energyResidual}
        </p>
        {items.length === 0 ? <p>{fi.journalEmpty}</p> : null}
        <ol>
          {items.map((item) => (
            <li key={selected + item.start}>
              <EventRow group={selected} item={item} />
            </li>
          ))}
        </ol>
        {view.net_kwh === null ? null : <p className="events-note">{fi.energyBalance}</p>}
      </section>
    </>
  );
}

function EventRow({ item, group }: { readonly item: EnergyEvent; readonly group: Group }) {
  const drive = group === 'drives';
  const [open, setOpen] = useState(false);
  const note = drive ? driveNote(item) : item.change_kwh === null ? fi.journalMissingPair : null;
  return (
    <details
      onToggle={(event) => {
        if (event.target === event.currentTarget) setOpen(event.currentTarget.open);
      }}
    >
      <summary className={'journal-row energy-' + group}>
        <span>
          {fi.energyRow[group]}
          <Icon name="next" />
        </span>
        <span>
          {stamp(item.start)}
          <small>{item.end === null ? fi.journalOpen : stamp(item.end)}</small>
          {item.data_loss ? <small className="day-loss">{fi.loss}</small> : null}
        </span>
        <span>{drive ? measured(item.distance_km, 'km') : null}</span>
        <span>
          {measured(item.change_kwh, 'kWh', true)}
          {drive && !item.included ? <small>{fi.energyExcluded}</small> : null}
          {drive && item.before_departure ? <small>{fi.energyBefore}</small> : null}
        </span>
      </summary>
      <div className="journal-detail">
        <dl className="journal-values">
          <Readings first={item.first} last={item.last} />
        </dl>
        {note === null ? null : <p>{note}</p>}
        {item.data_loss ? <p className="day-loss">{fi.energyGap}</p> : null}
        {open && drive && item.end !== null ? (
          <>
            {item.first === null || Date.parse(item.first.at) > Date.parse(item.start) ? (
              <p>{fi.inspectWholeDrive}</p>
            ) : null}
            <DriveInspection start={item.start} end={item.end} />
          </>
        ) : null}
      </div>
    </details>
  );
}
