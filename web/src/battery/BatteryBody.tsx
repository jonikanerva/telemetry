import type { BatteryHistory, CapacityChange, Gap, Reading } from 'telemetry-web-api-client';

import { TimeSeriesChart } from '../chart/TimeSeriesChart.js';
import { formatDateTimeNear, formatDuration, formatNumber, formatSigned, unitSymbol } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Parking } from './Parking.js';
import vehicle from './vehicle.svg';
import { statusLine } from './view-state.js';
import type { AvailableView } from './view-state.js';

export function DataBody({ view, history }: { readonly view: AvailableView; readonly history: BatteryHistory }) {
  const generatedAtMs = Date.parse(view.generated_at);
  const fromMs = Date.parse(view.range.from);
  const toMs = Date.parse(view.range.to);
  const gaps = view.gaps.items;
  const restarts = view.restarts.items;
  const axes = {
    gaps,
    gapsTruncated: view.gaps.truncated,
    restarts,
    fromMs,
    toMs,
    bucketSeconds: view.range.bucket_seconds,
    generatedAtMs,
  };
  const capacity = view.tiles.nominal_full_pack_energy;
  return (
    <div
      className="battery-body"
      data-testid="battery-data"
      data-freshness={view.status.freshness}
      data-connection={view.status.connection.state}
      data-gaps={gaps.length}
    >
      <div className="battery-overview">
        <Measurement label={fi.chartSocTitle} reading={view.tiles.soc} reference={generatedAtMs} />
        <img src={vehicle} width="510" height="207" alt="" />
        <div className="battery-energy">
          <Measurement label={fi.energyRemaining} reading={view.tiles.energy_remaining} reference={generatedAtMs} />
          <Measurement label={fi.nominalCapacity} reading={capacity.reading} reference={generatedAtMs} />
        </div>
        <p className="status-line" data-testid="status-line">
          {statusLine(view)}
        </p>
      </div>
      <TimeSeriesChart
        {...axes}
        title={fi.chartSocTitle}
        subtitle={fi.batteryHistory.charge}
        series={view.charts.soc}
        fixedDomain={[0, 100]}
        tone="primary"
        size="large"
      />
      <Parking key={view.range.key} stays={history.parking} truncated={history.parking_truncated} />
      <div className="battery-charts history-charts">
        <TimeSeriesChart
          {...axes}
          title={fi.batteryHistory.energyTitle}
          subtitle={fi.batteryHistory.energy}
          series={history.energy_remaining}
          fixedDomain={null}
          tone="primary"
          size="small"
        />
        <TimeSeriesChart
          {...axes}
          title={fi.chartCapacityTitle}
          subtitle={capacityText(capacity.change, history)}
          series={view.charts.nominal_full_pack_energy}
          fixedDomain={null}
          tone="secondary"
          size="small"
        />
        <TimeSeriesChart
          {...axes}
          title={fi.batteryHistory.coldTitle}
          subtitle={fi.batteryHistory.cold}
          series={history.module_min}
          fixedDomain={null}
          tone="secondary"
          size="small"
        />
        <TimeSeriesChart
          {...axes}
          title={fi.batteryHistory.hotTitle}
          subtitle={fi.batteryHistory.hot}
          series={history.module_max}
          fixedDomain={null}
          tone="primary"
          size="small"
        />
      </div>
      <p className="history-note">{fi.batteryHistory.spread}</p>
      <div className="event-lists">
        <GapList gaps={gaps} truncated={view.gaps.truncated} generatedAtMs={generatedAtMs} />
        <RestartList restarts={restarts} truncated={view.restarts.truncated} generatedAtMs={generatedAtMs} />
      </div>
    </div>
  );
}

function Measurement({
  label,
  reading,
  reference,
}: {
  readonly label: string;
  readonly reading: Reading;
  readonly reference: number;
}) {
  return (
    <div className="measurement">
      <span>{label}</span>
      {reading.state === 'missing' ? (
        <strong>{fi.unknownValue}</strong>
      ) : (
        <>
          <strong>
            {formatNumber(reading.value)} <span>{unitSymbol(reading.unit.symbol)}</span>
          </strong>
          {reading.unit.symbol === 'percent' ? (
            <svg className="charge-bar" aria-hidden="true" viewBox="0 0 100 4" preserveAspectRatio="none">
              <rect width={reading.value} height="4" fill="currentColor" />
            </svg>
          ) : null}
          <small>{formatDateTimeNear(Date.parse(reading.measured_at), reference)}</small>
          {reading.newer_unusable_at === null ? null : <small>{fi.newerUnusable}</small>}
        </>
      )}
    </div>
  );
}

function capacityText(change: CapacityChange, history: BatteryHistory): string {
  const at = (instant: string) => formatDateTimeNear(Date.parse(instant), Date.parse(history.report.generated_at));
  const first = history.first_capacity_at;
  const summary = fi.batteryHistory.capacity(
    fi.chartCapacitySubtitle,
    fi.batteryHistory.count(formatNumber(history.capacity_samples, 0)),
    first === null ? null : at(first),
    history.capacity_samples > 1 && change.state === 'value' ? at(change.to_at) : null,
  );
  const delta =
    change.state === 'value'
      ? fi.batteryHistory.difference(
          formatSigned(change.delta, 2),
          first === change.from_at ? null : at(change.from_at),
        )
      : '';
  return [summary, delta, fi.batteryHistory.health].filter(Boolean).join(' ');
}

function GapList({
  gaps,
  truncated,
  generatedAtMs,
}: {
  readonly gaps: readonly Gap[];
  readonly truncated: boolean;
  readonly generatedAtMs: number;
}) {
  return (
    <section className="events" aria-labelledby="gaps-title" data-testid="gap-list">
      <h2 id="gaps-title">{fi.gapsTitle}</h2>
      <p className="events-note">{fi.gapsClockNote}</p>
      {truncated ? (
        <p className="events-note" data-testid="gaps-truncated">
          {fi.gapsTruncated}
        </p>
      ) : null}
      {gaps.length === 0 ? (
        <p>{fi.gapsNone}</p>
      ) : (
        <div className="table-scroll" tabIndex={0} role="region" aria-label={fi.gapsTableLabel}>
          <table>
            <thead>
              <tr>
                <th scope="col">{fi.gapStart}</th>
                <th scope="col">{fi.gapDuration}</th>
                <th scope="col">{fi.gapReason}</th>
                <th scope="col">{fi.gapCount}</th>
              </tr>
            </thead>
            <tbody>
              {gaps.map((gap) => (
                <tr key={`${gap.kind}${gap.from}${gap.to}`} data-testid="gap-row">
                  <td>{formatDateTimeNear(Date.parse(gap.from), generatedAtMs)}</td>
                  <td>{formatDuration(Date.parse(gap.to) - Date.parse(gap.from))}</td>
                  <td>{fi.gapKinds[gap.kind]}</td>
                  <td>{fi.gapCountUnits[gap.count.of](formatNumber(gap.count.value, 0))}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </section>
  );
}

function RestartList({
  restarts,
  truncated,
  generatedAtMs,
}: {
  readonly restarts: readonly string[];
  readonly truncated: boolean;
  readonly generatedAtMs: number;
}) {
  return (
    <section className="events" aria-labelledby="restarts-title" data-testid="restart-list">
      <h2 id="restarts-title">{fi.restartsTitle}</h2>
      <p className="events-note">{fi.restartsNote}</p>
      {truncated ? <p className="events-note">{fi.restartsTruncated}</p> : null}
      {restarts.length === 0 ? (
        <p>{fi.restartsNone}</p>
      ) : (
        <ul className="restart-list">
          {restarts.map((at) => (
            <li key={at} data-testid="restart-item">
              {formatDateTimeNear(Date.parse(at), generatedAtMs)}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

export function LoadingBody() {
  return (
    <div className="battery-body" aria-hidden="true">
      <div className="chart-placeholder overview-placeholder" />
      <div className="chart-placeholder chart-placeholder-large" />
      <div className="chart-placeholder chart-placeholder-small" />
    </div>
  );
}
