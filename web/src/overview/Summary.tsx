import type { CalendarSample, CalendarView } from 'telemetry-web-api-client';
import vehicle from '../battery/vehicle.svg';
import { formatDateTimeNear, formatDuration, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Icon } from '../shell/Icon.js';
import { measured } from './view-state.js';

type Props = { readonly view: CalendarView };

// This panel always shows the newest observations, even on an earlier date.
export function CarPanel({ view }: Props) {
  const { signals, vehicle: status } = view;
  const soc = signals.soc_percent.latest;
  const limit = signals.charge_limit_percent.latest;
  const lock = signals.locked.latest;
  const when = (at: string) => formatDateTimeNear(Date.parse(at), Date.parse(view.generated_at));
  const connection = status.connection;
  const online =
    connection.state === 'connected'
      ? fi.connectionConnected(when(connection.at))
      : connection.state === 'disconnected'
        ? fi.connectionDisconnected(when(connection.at))
        : fi.connectionNone;
  const reading = (sample: CalendarSample | null, unit: string) =>
    sample?.value == null ? fi.unknownValue : formatNumber(sample.value) + ' ' + unit;
  return (
    <section className="battery-overview car-panel" aria-label={fi.latestReadings} data-freshness={status.freshness}>
      <div className="measurement">
        <h2>{fi.latestReadings}</h2>
        <span className="car-label">
          <Icon name="battery" />
          {fi.chartSocTitle}
        </span>
        {soc?.value == null ? (
          <b>{fi.unknownValue}</b>
        ) : (
          <>
            <strong>
              {formatNumber(soc.value)} <span>%</span>
            </strong>
            <svg className="charge-bar" aria-hidden="true" viewBox="0 0 100 4" preserveAspectRatio="none">
              <rect width={soc.value} height="4" fill="currentColor" />
              {limit?.value == null ? null : <line x1={limit.value} x2={limit.value} y1="0" y2="4" stroke="white" />}
            </svg>
          </>
        )}
        {soc === null ? null : <small>{when(soc.created_at)}</small>}
      </div>
      <img src={vehicle} width="510" height="207" alt="" />
      <div className="battery-energy">
        {(
          [
            ['charge', fi.energyRemaining, signals.energy_remaining_kwh.latest, 'kWh'],
            ['temperature', fi.outdoors, signals.outside_temp_c.latest, '°C'],
            ['car', fi.indoors, signals.inside_temp_c.latest, '°C'],
          ] as const
        ).map(([icon, label, sample, unit]) => (
          <div className="measurement" key={label}>
            <span className="car-label">
              <Icon name={icon} />
              {label}
            </span>
            <strong>{reading(sample, unit)}</strong>
            {sample === null ? null : <small>{when(sample.created_at)}</small>}
          </div>
        ))}
      </div>
      <div className="car-details">
        <span>
          {fi.chargeLimit} {reading(limit, '%')}
          {limit === null ? null : ' · ' + when(limit.created_at)}
        </span>
        <span>
          {lock?.value == null ? fi.lockUnknown : lock.value ? fi.locked : fi.unlocked}
          {lock === null ? null : ' · ' + when(lock.created_at)}
        </span>
        <span>{fi.noRangeEstimate}</span>
      </div>
      <p className="status-line">
        {online}
        {status.freshness === 'overdue'
          ? fi.freshnessOverdue
          : status.freshness === 'not_expected' || connection.state === 'disconnected'
            ? fi.freshnessNotExpected
            : null}
      </p>
    </section>
  );
}

function Metric({
  label,
  value,
  unit,
  note,
}: {
  readonly label: string;
  readonly value: string | null;
  readonly unit?: string;
  readonly note: string | null;
}) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>
        <b>
          {value ?? fi.notYet}
          {value === null || unit === undefined ? null : (
            <>
              {' '}
              <span>{unit}</span>
            </>
          )}
        </b>
        {note === null ? null : <small>{note}</small>}
      </dd>
    </div>
  );
}

export function Totals({ view }: Props) {
  const t = view.totals;
  const meter = view.signals.odometer_km.as_of;
  return (
    <div className="consumption-totals overview-totals">
      <dl className="metrics">
        <Metric
          label={fi.odometerChange}
          value={t.odometer_change_km === null ? null : formatNumber(t.odometer_change_km, 2)}
          unit="km"
          note={
            meter?.value == null
              ? null
              : fi.meter(measured(meter.value, 'km')) +
                ' · ' +
                formatDateTimeNear(Date.parse(meter.created_at), Date.parse(view.generated_at))
          }
        />
        <Metric
          label={fi.drivingTime}
          value={t.driving_seconds === null ? null : formatDuration(t.driving_seconds * 1000)}
          note={fi.drivesObserved(t.drives)}
        />
        <Metric
          label={fi.estimate}
          value={t.wh_per_km === null ? null : formatNumber(t.wh_per_km, 0)}
          unit="Wh/km"
          note={t.drive_km === null ? fi.noEstimate : fi.coveredDistance(measured(t.drive_km, 'km'))}
        />
        <Metric
          label={fi.driveEnergy}
          value={t.drive_kwh === null ? null : formatNumber(t.drive_kwh, 2)}
          unit="kWh"
          note={t.drives === 0 ? null : fi.driveCoverage(t.eligible_drives, t.drives)}
        />
      </dl>
      <details>
        <summary>{fi.explainTotals}</summary>
        <p>{fi.totalsExplanation}</p>
        <p>{fi.chargeCoverage(measured(t.charge_kwh, 'kWh', true), t.measured_charges, t.charges)}</p>
      </details>
    </div>
  );
}
