import { Link } from '@tanstack/react-router';
import type { CalendarDay, CalendarView } from 'telemetry-web-api-client';

import { DISPLAY_TIME_ZONE, formatClock, formatDayMonth } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Icon } from '../shell/Icon.js';
import { batteryRange, clockMinute, dayEvents, measured, partTime } from './view-state.js';
import type { Selection } from './selection.js';
import type { DayEvent } from './view-state.js';

const weekday = new Intl.DateTimeFormat('fi-FI', { weekday: 'short', timeZone: DISPLAY_TIME_ZONE });

function position(minute: number): string {
  return String((minute / (24 * 60)) * 100) + '%';
}

function Track({ day, events }: { readonly day: CalendarDay; readonly events: DayEvent[] }) {
  return (
    <span className="day-track">
      <svg width="100%" height="28" aria-hidden="true">
        {[0, 25, 50, 75, 100].map((x) => (
          <line key={x} x1={`${String(x)}%`} x2={`${String(x)}%`} y1="0" y2="28" />
        ))}
        {events.map(({ event, part }) => {
          const start = clockMinute(part.from, day);
          const end = event.state === 'end_unknown' ? start : clockMinute(part.to, day);
          // Keep even a shift lasting seconds visible at phone widths.
          const x = position(start);
          const y = event.kind === 'drive' ? 8 : 20;
          return (
            <line
              key={event.kind + event.start}
              className={event.kind}
              x1={x}
              y1={y}
              x2={position(Math.max(start, end))}
              y2={y}
            />
          );
        })}
      </svg>
      <span className="track-text">
        {events.map((item) => fi.kind[item.event.kind] + ' ' + partTime(item, day)).join(', ')}
      </span>
    </span>
  );
}

export function DayRows({ view, current }: { readonly view: CalendarView; readonly current: Selection }) {
  return (
    <section className="events day-rows" aria-labelledby="period-events">
      <div className="period-heading">
        <h2 id="period-events">{view.days.length === 7 ? fi.weekEvents : fi.periodEvents}</h2>
        <div className="track-key">
          <span className="drive">{fi.kind.drive}</span>
          <span className="charge">{fi.kind.charge}</span>
        </div>
      </div>
      <div className="day-row day-header" aria-hidden="true">
        <span>{fi.calendarDays[1]}</span>
        <span className="day-axis">
          {['00', '06', '12', '18', '24'].map((hour) => (
            <span key={hour}>{hour}</span>
          ))}
        </span>
        <span>{fi.chartSocTitle}</span>
        <span>{fi.calculatedDistance}</span>
        <span>{fi.chargeEnergy}</span>
      </div>
      {view.days.map((day) => {
        const t = day.totals;
        const events = dayEvents(day, view.journal.items).filter(({ event }) => event.kind !== 'parked');
        const loss = view.gaps.items.some(
          (gap) => Date.parse(gap.from) < Date.parse(day.to) && Date.parse(gap.to) >= Date.parse(day.from),
        );
        return (
          <Link
            className="day-row day-link"
            key={day.date}
            to="/"
            search={{ ...current, end: day.date, days: 1 }}
            data-day={day.date}
          >
            <span className="day-label">
              <b>{weekday.format(Date.parse(day.from))}</b> {formatDayMonth(Date.parse(day.from))}
              {day.partial ? <small>{fi.through(formatClock(Date.parse(day.to)))}</small> : null}
            </span>
            <Track day={day} events={events} />
            <span className="day-soc">
              <b>{batteryRange(t)}</b>
              <small>{fi.activities(t.drives, t.charges)}</small>
              {loss ? <small className="day-loss">{fi.loss}</small> : null}
            </span>
            <span className="day-distance">
              {measured(t.drive_km, 'km')}
              {t.eligible_drives < t.drives ? <small>{fi.driveCoverage(t.eligible_drives, t.drives)}</small> : null}
            </span>
            <span className="day-charge">
              {measured(t.charge_kwh, 'kWh', true)}
              {t.measured_charges < t.charges ? (
                <small>{fi.partialCharges(t.measured_charges, t.charges)}</small>
              ) : null}
            </span>
            <Icon name="next" />
          </Link>
        );
      })}
      <p className="events-note">{fi.rowsHelp}</p>
    </section>
  );
}
