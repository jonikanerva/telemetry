import { useNavigate } from '@tanstack/react-router';
import { useId, useRef, useState } from 'react';
import type { CalendarDay, CalendarEvent, CalendarView, EventPortion, EventReading } from 'telemetry-web-api-client';

import { formatDate, formatDuration, formatNumber } from '../format/format.js';
import { DriveInspection } from '../inspection/DriveInspection.js';
import { fi } from '../i18n/fi.js';
import { Icon } from '../shell/Icon.js';
import type { Selection } from './selection.js';
import { measured, partTime, preciseClock } from './view-state.js';

function timestamp(at: string): string {
  const ms = Date.parse(at);
  return fi.journalTime(formatDate(ms), preciseClock.format(ms));
}

function duration(from: string, to: string): string {
  const ms = Date.parse(to) - Date.parse(from);
  return ms < 60_000 ? fi.journalSeconds(Math.round(ms / 1000)) : formatDuration(ms);
}

function Reading({
  label,
  reading,
  unit,
}: {
  readonly label: string;
  readonly reading: EventReading | null;
  readonly unit: string;
}) {
  return (
    <div>
      <dt>{label}</dt>
      <dd>
        {reading === null ? (
          fi.notYet
        ) : (
          <>
            {formatNumber(reading.value)} {unit}
            <small>{timestamp(reading.at)}</small>
          </>
        )}
      </dd>
    </div>
  );
}

function Portion({
  event,
  part,
  day,
}: {
  readonly event: CalendarEvent;
  readonly part: EventPortion;
  readonly day: CalendarDay;
}) {
  const v = part.values;
  return (
    <div className="journal-portion">
      <span>
        {formatDate(Date.parse(day.from))}
        <small>{partTime({ event, part }, day)}</small>
      </span>
      {event.kind === 'drive' ? <span>{measured(v.distance_km, 'km')}</span> : null}
      <strong>{v.energy_change_kwh === null ? fi.incomplete : measured(v.energy_change_kwh, 'kWh', true)}</strong>
    </div>
  );
}

function EventDetails({ event, days }: { readonly event: CalendarEvent; readonly days: CalendarDay[] }) {
  const v = event.values;
  const end = event.state === 'in_progress' ? fi.journalOpen : fi.journalMissing;
  // The actual end can lie beyond the date being inspected. Never
  // substitute the clipped upper bound for a missing event end.
  const split =
    event.portions.length > 1 ||
    (event.end === null && days[0]?.partial === false) ||
    event.portions[0]?.from !== event.start ||
    (event.end !== null && event.portions[0].to !== event.end);
  return (
    <>
      {event.data_loss ? <p className="day-loss">{fi.journalLoss}</p> : null}
      <dl className="journal-values">
        <div>
          <dt>{fi.journalStart}</dt>
          <dd>{timestamp(event.start)}</dd>
        </div>
        <div>
          <dt>{fi.journalEnd}</dt>
          <dd>{event.end === null ? end : timestamp(event.end)}</dd>
        </div>
        <div>
          <dt>{fi.journalDuration}</dt>
          <dd>{event.end === null ? fi.notYet : duration(event.start, event.end)}</dd>
        </div>
        <div>
          <dt>{fi.journalEnergy}</dt>
          <dd>{measured(v.energy_change_kwh, 'kWh', true)}</dd>
        </div>
        {event.kind === 'drive' ? (
          <div>
            <dt>{fi.journalDistance}</dt>
            <dd>{measured(v.distance_km, 'km')}</dd>
          </div>
        ) : null}
        <Reading label={fi.journalSocStart} reading={v.soc_start_percent} unit="%" />
        <Reading label={fi.journalSocEnd} reading={v.soc_end_percent} unit="%" />
        <Reading label={fi.journalTempStart} reading={v.temperature_start_c} unit="°C" />
        <Reading label={fi.journalTempEnd} reading={v.temperature_end_c} unit="°C" />
      </dl>
      {event.end !== null && (v.energy_change_kwh === null || (event.kind === 'drive' && v.distance_km === null)) ? (
        <p className="events-note">{fi.journalMissingPair}</p>
      ) : null}
      {split ? (
        <>
          <h4>{days.length === 1 ? fi.journalPart : fi.journalParts}</h4>
          {event.portions.map((part) => {
            const day = days.find(
              (d) => Date.parse(part.from) >= Date.parse(d.from) && Date.parse(part.to) <= Date.parse(d.to),
            );
            return day === undefined ? null : <Portion key={part.from} event={event} part={part} day={day} />;
          })}
        </>
      ) : null}
    </>
  );
}

function EntryRow({ event, days }: { readonly event: CalendarEvent; readonly days: CalendarDay[] }) {
  const [expanded, setExpanded] = useState(false);
  const control = useRef<HTMLButtonElement>(null);
  const id = useId();
  const part = event.portions[0];
  const day = days[0];
  if (part === undefined || day === undefined) return null;
  const single = days.length === 1;
  const v = single ? part.values : event.values;
  const close = () => {
    setExpanded(false);
    control.current?.focus();
  };
  return (
    <li
      onKeyDown={(e) => {
        if (expanded && e.key === 'Escape') close();
      }}
    >
      <button
        className="journal-row"
        type="button"
        ref={control}
        aria-expanded={expanded}
        aria-controls={expanded ? id : undefined}
        onClick={() => {
          if (expanded) close();
          else setExpanded(true);
        }}
      >
        <span className={event.kind}>
          {fi.kind[event.kind]}
          <Icon name="next" />
        </span>
        <span>
          {single ? partTime({ event, part }, day) : timestamp(event.start)}
          {event.start !== part.from ? <small>{fi.fromEarlier}</small> : null}
          {single && event.end !== null && event.end !== part.to ? <small>{fi.continues}</small> : null}
          {single && !day.partial && event.state === 'in_progress' ? <small>{fi.journalOpen}</small> : null}
          {!single && event.end === null ? (
            <small>{event.state === 'in_progress' ? fi.journalOpen : fi.journalMissing}</small>
          ) : null}
          {event.data_loss ? <small className="day-loss">{fi.loss}</small> : null}
        </span>
        <span>{event.kind === 'drive' ? measured(v.distance_km, 'km') : null}</span>
        <span>{v.energy_change_kwh === null ? fi.incomplete : measured(v.energy_change_kwh, 'kWh', true)}</span>
      </button>
      {expanded ? (
        <section id={id} className="journal-detail" aria-labelledby={id + '-heading'}>
          <div className="period-heading">
            <h3 id={id + '-heading'}>
              {fi.journalDetails} · {fi.kind[event.kind]}
            </h3>
            <button type="button" onClick={close}>
              {fi.journalClose}
            </button>
          </div>
          <EventDetails event={event} days={days} />
          {event.kind === 'drive' && event.end !== null ? (
            <DriveInspection start={event.start} end={event.end} />
          ) : null}
        </section>
      ) : null}
    </li>
  );
}

export function Journal({ view, current }: { readonly view: CalendarView; readonly current: Selection }) {
  const navigate = useNavigate({ from: '/' });
  const filtered = view.journal.items.filter((e) => !current.kind || e.kind === current.kind);
  const single = current.days === 1;
  return (
    <section className="events daily-events" aria-labelledby="daily-title">
      <div className="period-heading">
        <h2 id="daily-title">{single ? fi.dayEvents : fi.journalTitle}</h2>
        <div className="journal-filters" role="group" aria-label={fi.journalFilter}>
          {(['all', 'drive', 'charge', 'parked'] as const).map((kind) => (
            <button
              key={kind}
              type="button"
              aria-pressed={(current.kind ?? 'all') === kind}
              onClick={() => {
                const search = { days: current.days, end: current.end, ...(kind === 'all' ? {} : { kind }) };
                void navigate({ search, resetScroll: false, replace: true });
              }}
            >
              {fi.journalKinds[kind]}
            </button>
          ))}
        </div>
      </div>
      <p className="events-note">
        {single ? fi.dayParts : fi.journalSign} {fi.journalHint}
      </p>
      {filtered.length === 0 ? <p>{single && !current.kind ? fi.noDayEvents : fi.journalEmpty}</p> : null}
      <ol>
        {filtered.map((event) => (
          <EntryRow key={event.kind + event.start} event={event} days={view.days} />
        ))}
      </ol>
    </section>
  );
}
