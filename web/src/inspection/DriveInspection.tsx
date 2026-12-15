import './inspection.css';
import { useQuery } from '@tanstack/react-query';
import { useId, useState } from 'react';
import { api, unwrap } from 'telemetry-web-api-client';
import type { DrivePair, DriveView, EventReading } from 'telemetry-web-api-client';
import { formatDate, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { measured, preciseClock } from '../overview/view-state.js';
import { toViewState } from '../view-state.js';
import { Timeline } from './Timeline.js';
import type { Group } from './Timeline.js';
import { delta, span, valid } from './trace.js';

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
  const speeds = valid(view.during.speed_kmh).map((p) => p.value);
  const outside = valid(view.during.outside_c).map((p) => p.value);
  const duration = Date.parse(view.end) - Date.parse(view.start);
  const distance = delta(view.odometer_km);
  const speed = distance !== null && duration > 0 ? (distance * 3600000) / duration : null;
  const peak = speeds.length ? Math.max(...speeds) : null;
  const average = outside.length ? outside.reduce((sum, v) => sum + v, 0) / outside.length : null;
  const energy = delta(view.energy_kwh);
  const metrics = [
    [fi.estimate, view.wh_per_km === null ? fi.noEstimate : formatNumber(view.wh_per_km, 0) + ' Wh/km'],
    [fi.energyUsed, measured(energy === null ? null : -energy, 'kWh')],
    [fi.inspectChange, measured(delta(view.soc_percent), '%-yks.', true)],
    [fi.inspectMean, measured(speed, 'km/h')],
    [fi.inspectPeak, measured(peak, 'km/h')],
    [fi.inspectOutside, measured(average, '°C')],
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
      {energy !== null &&
      view.energy_kwh.start !== null &&
      Date.parse(view.energy_kwh.start.at) < Date.parse(view.start) ? (
        <p className="day-loss">{fi.inspectEarlier}</p>
      ) : null}
      <details>
        <summary>{fi.inspectSource}</summary>
        <Pair label={fi.inspectOdometer} pair={view.odometer_km} unit="km" />
        <Pair label={fi.inspectSoc} pair={view.soc_percent} unit="%" />
        <Pair label={fi.energyRemaining} pair={view.energy_kwh} unit="kWh" />
        <p>{fi.inspectLimits}</p>
        <p>{fi.inspectSampling}</p>
      </details>
    </>
  );
}

function Before({ view }: { readonly view: DriveView }) {
  const energy = span(view.before.energy_kwh);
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
      <Pair label={fi.inspectCabin} pair={span(view.before.inside_c)} unit="°C" />
      <Pair label={fi.energyRemaining} pair={energy} unit="kWh" />
      <p>
        {fi.journalEnergy} · <strong>{measured(delta(energy), 'kWh', true)}</strong>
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
