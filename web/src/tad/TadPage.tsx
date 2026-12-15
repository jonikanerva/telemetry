import './tad.css';
import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import { api, unwrap } from 'telemetry-web-api-client';
import type { TadDrive, TadView } from 'telemetry-web-api-client';

import { FailureNotice } from '../battery/BatteryPage.js';
import { failureReason, statusText } from '../battery/view-state.js';
import { formatClock, formatDate, formatDateTime, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { dayCounts, PeriodControls } from '../overview/OverviewPage.js';
import type { Selection } from '../overview/selection.js';
import { measured, preciseClock } from '../overview/view-state.js';
import { Icon } from '../shell/Icon.js';
import { toViewState } from '../view-state.js';
import { driveReading } from './view-state.js';

const text = fi.tad;

export function TadPage({ current, today }: { readonly current: Selection; readonly today: string }) {
  const { end, days, kind } = current;
  const query = useQuery({
    queryKey: ['tad', end, days],
    queryFn: async ({ signal }) => unwrap(await api.getTad({ end, days: dayCounts[days] }, { signal })),
  });
  const state = toViewState(query);
  const back = { end, days, ...(kind === undefined ? {} : { kind }) };
  return (
    <section className="battery overview tad" aria-labelledby="tad-title" data-state={state.kind}>
      <Link to="/" search={back} className="energy-link">
        <Icon name="previous" />
        {fi.backToOverview}
      </Link>
      <div className="report-header">
        <div>
          <h1 id="tad-title">{text.title}</h1>
          <p role="status">
            {state.kind === 'loading'
              ? text.loading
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
      {state.kind === 'data' ? <Report view={state.data} /> : null}
    </section>
  );
}

function Report({ view }: { readonly view: TadView }) {
  const { latest, status, drives } = view;
  return (
    <>
      {status === null ? null : (
        <p className="status-line" data-freshness={status.freshness}>
          {statusText(status, view.generated_at)}
        </p>
      )}
      <section className="events tad-summary" aria-labelledby="tad-reset">
        <div className="period-heading">
          <h2 id="tad-reset">{text.sinceReset}</h2>
          {latest === null ? null : <span>{text.latest(formatDateTime(Date.parse(latest.at)))}</span>}
        </div>
        {latest === null ? (
          <p>{text.noPair}</p>
        ) : (
          <>
            <dl className="metrics">
              <div>
                <dt>{text.share}</dt>
                <dd>
                  {formatNumber(latest.share_percent)} <span>%</span>
                </dd>
              </div>
              <div>
                <dt>{text.assisted}</dt>
                <dd>
                  {formatNumber(latest.assisted_km)} <span>km</span>
                </dd>
              </div>
              <div>
                <dt>{text.total}</dt>
                <dd>
                  {formatNumber(latest.total_km)} <span>km</span>
                </dd>
              </div>
            </dl>
            <svg viewBox="0 0 100 1" preserveAspectRatio="none" aria-hidden="true">
              <rect width={latest.share_percent} height="1" />
            </svg>
            <p className="events-note">{text.resetNote}</p>
          </>
        )}
      </section>
      {view.truncated ? <p className="losses">{fi.calendarTruncated}</p> : null}
      {view.gaps.items.length > 0 ? <p className="losses">{fi.calendarLoss(view.gaps.items.length)}</p> : null}
      <section className="events daily-events" aria-labelledby="tad-drives">
        <div className="period-heading">
          <h2 id="tad-drives">{text.drives}</h2>
          {drives.length === 0 ? null : (
            <span>{text.coverage(drives.filter((d) => d.evidence.kind === 'observed').length, drives.length)}</span>
          )}
        </div>
        {drives.length === 0 ? (
          <p>{text.empty}</p>
        ) : (
          <>
            <p className="events-note">{text.help}</p>
            <ol>
              {drives.map((drive) => (
                <li key={drive.start}>
                  <Drive drive={drive} />
                </li>
              ))}
            </ol>
          </>
        )}
      </section>
    </>
  );
}

function stamp(at: string): string {
  const ms = Date.parse(at);
  return fi.journalTime(formatDate(ms), preciseClock.format(ms));
}

function Drive({ drive }: { readonly drive: TadDrive }) {
  const { evidence, start, end } = drive;
  const reading = driveReading(drive);
  return (
    <details>
      <summary className="journal-row drive">
        <span>
          <Icon name="next" />
          {formatDate(Date.parse(start))}
        </span>
        <span>
          {formatClock(Date.parse(start))}–{formatClock(Date.parse(end))}
          <small>
            {text.drive} · {measured(drive.distance_km, 'km')}
          </small>
        </span>
        <span>
          <b>
            {text.link} · {reading.label}
          </b>
          <small className={evidence.kind === 'observed' ? undefined : 'day-loss'}>{reading.detail}</small>
        </span>
        {reading.share === null ? null : <span>{reading.share}</span>}
      </summary>
      <div className="journal-detail">
        <dl className="journal-values">
          <div>
            <dt>{fi.journalStart}</dt>
            <dd>{stamp(start)}</dd>
          </div>
          <div>
            <dt>{fi.journalEnd}</dt>
            <dd>{stamp(end)}</dd>
          </div>
          {evidence.kind === 'observed' ? (
            <>
              <div>
                <dt>{text.window}</dt>
                <dd>
                  {stamp(evidence.from)}
                  <br />
                  {stamp(evidence.to)}
                </dd>
              </div>
              <div>
                <dt>{text.observedTotal}</dt>
                <dd>{measured(evidence.total_km, 'km')}</dd>
              </div>
            </>
          ) : null}
        </dl>
        {evidence.kind === 'observed' && reading.share === null ? <p className="events-note">{text.noShare}</p> : null}
      </div>
    </details>
  );
}
