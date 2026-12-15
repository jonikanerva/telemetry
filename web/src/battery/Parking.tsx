import { useState } from 'react';
import type { EventReading, ParkingObservation } from 'telemetry-web-api-client';
import { formatDate, formatDuration, formatNumber, formatSigned } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { preciseClock } from '../overview/view-state.js';

function time(at: string) {
  const ms = Date.parse(at);
  return fi.journalTime(formatDate(ms), preciseClock.format(ms));
}

function reading(sample: EventReading | null, unit: string) {
  if (sample === null) return fi.technical.absent;
  return (
    <>
      {formatNumber(sample.value, 2)} {unit} <small>{time(sample.at)}</small>
    </>
  );
}

function Stay({ stay }: { readonly stay: ParkingObservation }) {
  const { first, last, change_points: change, samples } = stay;
  const activity = [
    [fi.batteryHistory.heater, stay.heater_at],
    [fi.batteryHistory.climate, stay.climate_at],
    [fi.technical.sentry, stay.sentry_at],
  ] as const;
  return (
    <details className="parking-stay">
      <summary>
        <span>
          {time(stay.start)}{' '}
          <small>{fi.batteryHistory.duration(formatDuration(Date.parse(stay.end) - Date.parse(stay.start)))}</small>
        </span>
        <span>
          {change === null ? fi.batteryHistory.missing : `${formatSigned(change, 2)} %-yks.`}{' '}
          <small>
            {fi.batteryHistory.count(formatNumber(samples, 0))}
            {first !== null && last !== null
              ? fi.batteryHistory.span(formatDuration(Date.parse(last.at) - Date.parse(first.at)))
              : ''}
          </small>
        </span>
      </summary>
      <p>{fi.batteryHistory.ended(time(stay.end))}</p>
      <dl>
        <div>
          <dt>{fi.batteryHistory.first}</dt>
          <dd>{reading(first, '%')}</dd>
        </div>
        <div>
          <dt>{fi.batteryHistory.last}</dt>
          <dd>{reading(last, '%')}</dd>
        </div>
        <div>
          <dt>{fi.batteryHistory.outsideFirst}</dt>
          <dd>{reading(stay.outside_first, '°C')}</dd>
        </div>
        <div>
          <dt>{fi.batteryHistory.outsideLast}</dt>
          <dd>{reading(stay.outside_last, '°C')}</dd>
        </div>
        {activity.map(([label, at]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>
              {at === null ? (
                fi.technical.absent
              ) : (
                <>
                  {fi.batteryHistory.observed} <small>{time(at)}</small>
                </>
              )}
            </dd>
          </div>
        ))}
      </dl>
      <p>{fi.batteryHistory.activity}</p>
    </details>
  );
}

export function Parking({
  stays,
  truncated,
}: {
  readonly stays: readonly ParkingObservation[];
  readonly truncated: boolean;
}) {
  const [all, setAll] = useState(false);
  return (
    <section className="parking events" aria-labelledby="parking-title">
      <h2 id="parking-title">{fi.batteryHistory.title}</h2>
      <p className="events-note">{fi.batteryHistory.coverage}</p>
      {truncated ? <p className="notice notice-info">{fi.batteryHistory.truncated}</p> : null}
      {stays.length === 0 ? <p>{fi.batteryHistory.empty}</p> : null}
      {(all ? stays : stays.slice(0, 3)).map((stay) => (
        <Stay key={stay.start} stay={stay} />
      ))}
      {stays.length > 3 ? (
        <button
          type="button"
          className="refresh"
          aria-expanded={all}
          onClick={() => {
            setAll(!all);
          }}
        >
          {all ? fi.batteryHistory.recent : fi.batteryHistory.all(formatNumber(stays.length, 0))}
        </button>
      ) : null}
    </section>
  );
}
