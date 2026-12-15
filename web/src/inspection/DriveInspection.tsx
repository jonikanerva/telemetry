import './inspection.css';
import { useQuery } from '@tanstack/react-query';
import { useId, useState } from 'react';
import { api, unwrap } from 'telemetry-web-api-client';
import type { DrivePair, DriveView, EventReading } from 'telemetry-web-api-client';
import { formatDate, formatDuration, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { measured, preciseClock } from '../overview/view-state.js';
import { toViewState } from '../view-state.js';
import { Timeline } from './Timeline.js';
import type { Group } from './Timeline.js';

type Selection = { readonly start: string; readonly end: string };

export function DriveInspection({ start, end }: Selection) {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="inspection">
      <button
        type="button"
        className="inspection-open"
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onClick={() => {
          setOpen(!open);
        }}
      >
        {open ? fi.inspectClose : fi.inspectOpen}
      </button>
      {open ? (
        <div id={id}>
          <Request start={start} end={end} />
        </div>
      ) : null}
    </div>
  );
}

function Request({ start, end }: Selection) {
  const query = useQuery({
    queryKey: ['drive', start, end],
    queryFn: async ({ signal }) => unwrap(await api.getDrive({ start, end }, { signal })),
    gcTime: 0,
  });
  const state = toViewState(query);
  if (state.kind === 'loading') return <p role="status">{fi.inspectLoading}</p>;
  if (state.kind === 'unavailable')
    return (
      <div role="alert">
        {fi.unavailableTitle}{' '}
        <button
          type="button"
          onClick={() => {
            void query.refetch();
          }}
        >
          {fi.retry}
        </button>
      </div>
    );
  return <Inspection view={state.data} />;
}

function at(timestamp: string) {
  const ms = Date.parse(timestamp);
  return fi.journalTime(formatDate(ms), preciseClock.format(ms));
}

function Pair({ pair, label, unit }: { readonly pair: DrivePair; readonly label: string; readonly unit: string }) {
  const cell = (reading: EventReading | null) => (
    <span>
      {reading === null ? (
        fi.notYet
      ) : (
        <>
          {formatNumber(reading.value, unit === 'km' ? 3 : 2)} {unit}
          <small>{at(reading.at)}</small>
        </>
      )}
    </span>
  );
  return (
    <div className="inspection-pair">
      <b>{label}</b>
      {cell(pair.start)}
      {cell(pair.end)}
    </div>
  );
}

function Stats({ view }: { readonly view: DriveView }) {
  const seconds = view.duration_seconds;
  const metrics = [
    [fi.estimate, view.wh_per_km === null ? fi.noEstimate : formatNumber(view.wh_per_km, 0) + ' Wh/km'],
    [fi.journalDistance, measured(view.distance_km, 'km')],
    [fi.journalDuration, seconds < 60 ? fi.journalSeconds(Math.round(seconds)) : formatDuration(seconds * 1000)],
    [fi.energyUsed, measured(view.energy_used_kwh, 'kWh')],
    [fi.inspectChange, measured(view.soc_change_points, '%-yks.', true)],
    [fi.inspectMean, measured(view.mean_speed_kmh, 'km/h')],
    [fi.inspectPeak, measured(view.peak_speed_kmh, 'km/h')],
    [fi.inspectOutside, measured(view.mean_outside_c, '°C')],
  ] as const;
  return (
    <>
      <dl className="inspection-stats">
        {metrics.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      {view.includes_pre_departure ? <p className="day-loss">{fi.inspectEarlier}</p> : null}
      <details>
        <summary>{fi.inspectSource}</summary>
        <Pair label={fi.inspectOdometer} pair={view.odometer_km} unit="km" />
        <Pair label={fi.inspectSoc} pair={view.soc_percent} unit="%" />
        <Pair label={fi.energyRemaining} pair={view.energy_kwh} unit="kWh" />
        <p>{fi.inspectLimits}</p>
        <h4>{fi.inspectCadence}</h4>
        <p>{fi.inspectIntervals}</p>
        <p>{fi.inspectExtras}</p>
        <p>{fi.inspectSampling}</p>
      </details>
    </>
  );
}

function Before({ view }: { readonly view: DriveView }) {
  const observations = [
    [fi.inspectDefrost, view.defrost_at],
    [fi.inspectHeater, view.heater_at],
    [fi.inspectHvac, view.hvac_at],
  ] as const;
  return (
    <div className="inspection-before">
      <p>
        {at(view.from)} – {at(view.start)}. {fi.inspectWindow}
      </p>
      {view.charging_observed ? <strong>{fi.inspectCharging}</strong> : null}
      <Pair label={fi.inspectCabin} pair={view.before_cabin_c} unit="°C" />
      <Pair label={fi.energyRemaining} pair={view.before_energy_kwh} unit="kWh" />
      <p>
        {fi.journalEnergy} · <strong>{measured(view.before_energy_change_kwh, 'kWh', true)}</strong>
      </p>
      {observations.every(([, time]) => time === null) ? (
        <p>{fi.inspectNoActivity}</p>
      ) : (
        <ul aria-label={fi.inspectActivity}>
          {observations.map(([label, time]) =>
            time === null ? null : (
              <li key={label}>
                {label} · {preciseClock.format(Date.parse(time))}
              </li>
            ),
          )}
        </ul>
      )}
      <p>{fi.inspectCaution}</p>
    </div>
  );
}

function Inspection({ view }: { readonly view: DriveView }) {
  const [group, select] = useState<Group>('motion');
  const choices = [
    ['motion', fi.inspectMotion],
    ['temperature', fi.inspectTemperature],
    ['before', fi.inspectBefore],
  ] as const;
  return (
    <div className="inspection-body">
      <h4>{fi.inspectTitle}</h4>
      {view.truncated || view.gaps.truncated ? <p className="day-loss">{fi.inspectTruncated}</p> : null}
      {view.gaps.items.length > 0 ? <p className="day-loss">{fi.inspectLoss}</p> : null}
      <Stats view={view} />
      <div role="group" aria-label={fi.inspectChoice} className="inspection-groups">
        {choices.map(([key, label]) => (
          <button
            type="button"
            key={key}
            aria-pressed={group === key}
            onClick={() => {
              select(key);
            }}
          >
            {label}
          </button>
        ))}
      </div>
      {group === 'before' ? <Before view={view} /> : null}
      <Timeline key={group === 'before' ? 'before' : 'during'} group={group} view={view} />
    </div>
  );
}
