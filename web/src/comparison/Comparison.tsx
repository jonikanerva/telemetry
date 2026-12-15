import './comparison.css';

import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import { api, unwrap } from 'telemetry-web-api-client';
import type { CalendarEvent, CalendarQuery, ComparedDrive, DriveComparison } from 'telemetry-web-api-client';
import { formatClock, formatDate, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { DriveInspection } from '../inspection/DriveInspection.js';
import { measured, preciseClock } from '../overview/view-state.js';
import { toViewState } from '../view-state.js';
import { comparisonNote, span } from './view-state.js';

export function Comparison({ events, end, days }: CalendarQuery & { readonly events: CalendarEvent[] }) {
  const [selected, select] = useState<string[]>([]);
  const [submitted, submit] = useState(false);
  const drives = events.flatMap((e) =>
    e.kind === 'drive' && e.end !== null ? [{ start: e.start, end: e.end, distance: e.values.distance_km }] : [],
  );
  return (
    <details className="events comparison">
      <summary>{fi.compareTitle}</summary>
      {drives.length === 0 ? (
        <p>{fi.compareNone}</p>
      ) : (
        <>
          <p>{fi.compareRoute}</p>
          <fieldset>
            <legend>{fi.compareList}</legend>
            {drives.map((d) => (
              <label key={d.start}>
                <input
                  type="checkbox"
                  checked={selected.includes(d.start)}
                  onChange={(e) => {
                    submit(false);
                    select(e.currentTarget.checked ? [...selected, d.start] : selected.filter((s) => s !== d.start));
                  }}
                />
                <span>{span(d.start, d.end)}</span>
                <strong>{measured(d.distance, 'km')}</strong>
              </label>
            ))}
          </fieldset>
          <button
            type="button"
            className="compare-submit"
            disabled={selected.length === 0}
            aria-disabled={submitted || undefined}
            onClick={() => {
              if (!submitted) submit(true);
            }}
          >
            {fi.compareSubmit(selected.length)}
          </button>
          {submitted ? <Result end={end} days={days} starts={selected.join(',')} /> : null}
        </>
      )}
    </details>
  );
}

function Result({ end, days, starts }: CalendarQuery & { readonly starts: string }) {
  const query = useQuery({
    queryKey: ['drive-comparison', end, days, starts],
    queryFn: async ({ signal }) => unwrap(await api.getDriveComparison({ end, days, starts }, { signal })),
    gcTime: 0,
  });
  const state = toViewState(query);
  if (state.kind === 'loading') return <p role="status">{fi.compareLoading}</p>;
  if (state.kind === 'unavailable')
    return (
      <div role="alert">
        {fi.unavailableTitle}{' '}
        <button
          className="compare-submit"
          type="button"
          onClick={() => {
            void query.refetch();
          }}
        >
          {fi.retry}
        </button>
      </div>
    );
  return <Report view={state.data} />;
}

function Report({ view }: { readonly view: DriveComparison }) {
  const note = comparisonNote(view);
  return (
    <section aria-labelledby="compare-title">
      <div className="period-heading">
        <h2 id="compare-title">{fi.compareResult}</h2>
        <span>{fi.fetchedAt(formatClock(Date.parse(view.generated_at)))}</span>
      </div>
      {view.truncated ? <p className="losses">{fi.calendarTruncated}</p> : null}
      <div role="status">
        <dl className="journal-values">
          <div>
            <dt>{fi.compareIncluded}</dt>
            <dd>{fi.driveCoverage(view.included, view.drives.length)}</dd>
          </div>
          <div>
            <dt>{fi.includedDistance}</dt>
            <dd>{measured(view.covered_km, 'km')}</dd>
          </div>
          <div>
            <dt>{fi.energyUsed}</dt>
            <dd>{measured(view.energy_kwh, 'kWh')}</dd>
          </div>
          {view.wh_per_km === null ? null : (
            <div>
              <dt>{fi.compareWeighted}</dt>
              <dd className="compare-total">{formatNumber(view.wh_per_km, 0)} Wh/km</dd>
            </div>
          )}
        </dl>
        {note === null ? null : <p>{note}</p>}
      </div>
      <p className="events-note">
        {fi.compareRules} {fi.compareBefore}
      </p>
      {view.drives.map((drive) => (
        <Row key={drive.start} drive={drive} />
      ))}
    </section>
  );
}

function Row({ drive }: { readonly drive: ComparedDrive }) {
  return (
    <article className="journal-detail">
      <div className="period-heading">
        <h3>{span(drive.start, drive.end)}</h3>
        <strong>{drive.included ? fi.compareIncluded : fi.compareExcluded}</strong>
      </div>
      <dl className="journal-values">
        <div>
          <dt>{fi.estimate}</dt>
          <dd>{drive.wh_per_km === null ? fi.noEstimate : formatNumber(drive.wh_per_km, 0) + ' Wh/km'}</dd>
        </div>
        <div>
          <dt>{fi.journalDistance}</dt>
          <dd>{measured(drive.distance_km, 'km')}</dd>
        </div>
        <div>
          <dt>{fi.energyUsed}</dt>
          <dd>{measured(drive.energy_kwh, 'kWh')}</dd>
        </div>
        <div>
          <dt>{fi.inspectMean}</dt>
          <dd>{measured(drive.mean_speed_kmh, 'km/h')}</dd>
        </div>
        <div>
          <dt>{fi.inspectOutside}</dt>
          <dd>
            {measured(drive.mean_outside_c, '°C')}
            <small>{fi.compareSamples(drive.outside_samples)}</small>
          </dd>
        </div>
      </dl>
      {drive.data_loss ? <p className="day-loss">{fi.journalLoss}</p> : null}
      {drive.short ? <p>{fi.energyShort}</p> : null}
      {drive.distance_km === null ? <p>{fi.energyMissingDistance}</p> : null}
      {drive.energy_kwh === null ? <p>{fi.compareMissingEnergy}</p> : null}
      {drive.earlier_energy_at === null ? null : (
        <p>
          {fi.compareEarlier(
            fi.journalTime(
              formatDate(Date.parse(drive.earlier_energy_at)),
              preciseClock.format(Date.parse(drive.earlier_energy_at)),
            ),
          )}
        </p>
      )}
      <DriveInspection start={drive.start} end={drive.end} />
    </article>
  );
}
