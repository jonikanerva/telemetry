import './vehicle.css';

import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';
import { api, unwrap } from 'telemetry-web-api-client';
import type { RangeKey, Signal, VehicleSnapshot } from 'telemetry-web-api-client';

import { FailureNotice } from '../battery/BatteryPage.js';
import { failureReason } from '../battery/view-state.js';
import { formatClock, formatDate, formatDateTimeNear, formatDuration } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Icon } from '../shell/Icon.js';
import { toViewState } from '../view-state.js';
import { readingText, tyres } from './readings.js';

export function VehiclePage({ range }: { readonly range: RangeKey }) {
  const query = useQuery({
    queryKey: ['snapshot'],
    queryFn: async ({ signal }) => unwrap(await api.getSnapshot({ signal })),
  });
  const state = toViewState(query);
  return (
    <section className="vehicle-page" aria-labelledby="vehicle-title">
      <div className="report-header">
        <div>
          <div className="report-title">
            <h1 id="vehicle-title">{fi.technical.title}</h1>
            <Link to="/battery" className="vehicle-link" search={{ range }}>
              <Icon name="previous" /> {fi.navBattery}
            </Link>
          </div>
          <p role="status">
            {query.isFetching
              ? fi.refreshing
              : state.kind === 'data'
                ? fi.fetchedAt(formatClock(Date.parse(state.data.generated_at)))
                : fi.loadFailed}
          </p>
        </div>
        <button
          type="button"
          aria-label={fi.refresh}
          className="refresh"
          aria-disabled={query.isFetching || undefined}
          onClick={() => {
            if (!query.isFetching) void query.refetch();
          }}
        >
          <Icon name="refresh" />
          <span>{fi.refresh}</span>
        </button>
      </div>
      {state.kind === 'unavailable' ? (
        <FailureNotice title={fi.unavailableTitle} reason={failureReason(query.error)} />
      ) : null}
      {state.kind === 'data' ? <Details snapshot={state.data} /> : null}
    </section>
  );
}

function Details({ snapshot }: { readonly snapshot: VehicleSnapshot }) {
  const { signals, vehicle } = snapshot;
  const now = Date.parse(snapshot.generated_at);
  function item(label: string, signal: Signal | null, format: Parameters<typeof readingText>[1]) {
    const at = signal === null ? null : Date.parse(signal.created_at);
    return (
      <div key={label} className="vehicle-item" data-kind={signal?.value.kind}>
        <dt>{label}</dt>
        <dd>
          <strong>{readingText(signal?.value, format)}</strong>
          {at === null ? null : (
            <time dateTime={signal?.created_at} data-earlier={formatDate(at) !== formatDate(now)}>
              {fi.technical.reported(formatDateTimeNear(at, now), formatDuration(now - at))}
            </time>
          )}
        </dd>
      </div>
    );
  }
  return (
    <>
      <p className="status-line" data-freshness={vehicle.freshness}>
        {vehicle.freshness === null
          ? fi.technical.empty
          : vehicle.freshness === 'overdue'
            ? fi.technical.overdue
            : vehicle.connection.state === 'disconnected' || vehicle.freshness === 'not_expected'
              ? fi.technical.asleep
              : fi.technical.recent}{' '}
        {fi.technical.timing}
      </p>
      <div className="vehicle-panels">
        <section aria-labelledby="tyres-title">
          <h2 id="tyres-title">{fi.technical.pressure}</h2>
          <p>{fi.technical.pressureTime}</p>
          <dl className="tyre-grid">{tyres.map(([key, label]) => item(label, signals[key], 'bar'))}</dl>
          <dl>
            {item(fi.technical.hardWarning, signals.TpmsHardWarnings, 'flags')}
            {item(fi.technical.softWarning, signals.TpmsSoftWarnings, 'flags')}
          </dl>
        </section>
        <section aria-labelledby="software-title">
          <h2 id="software-title">{fi.technical.software}</h2>
          <dl>
            {item(fi.technical.version, signals.Version, 'version')}
            {item(fi.technical.available, signals.SoftwareUpdateAvailable, 'yesNo')}
            {item(fi.technical.updateVersion, signals.SoftwareUpdateVersion, 'version')}
            {item(fi.technical.inProgress, signals.SoftwareUpdateInProgress, 'yesNo')}
            {item(fi.technical.downloaded, signals.SoftwareUpdateDownloadPercentComplete, '%')}
            {item(fi.technical.installed, signals.SoftwareUpdateInstallationPercentComplete, '%')}
            {item(fi.technical.duration, signals.SoftwareUpdateExpectedDurationMinutes, 'min')}
          </dl>
        </section>
        <section aria-labelledby="settings-title">
          <h2 id="settings-title">{fi.technical.settings}</h2>
          <dl>
            {item(fi.chargeLimit, signals.ChargeLimitSoc, '%')}
            {item(fi.technical.keeper, signals.ClimateKeeperMode, 'state')}
            {item(fi.technical.precondition, signals.PreconditioningEnabled, 'yesNo')}
            {item(fi.technical.sentry, signals.SentryMode, 'sentry')}
            {item(fi.technical.locked, signals.Locked, 'yesNo')}
          </dl>
        </section>
      </div>
    </>
  );
}
