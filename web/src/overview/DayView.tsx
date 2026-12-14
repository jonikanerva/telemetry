import type { CalendarDay, CalendarView, Point, Series } from 'telemetry-web-api-client';
import { TimeSeriesChart } from '../chart/TimeSeriesChart.js';
import { gapBetween } from '../chart/geometry.js';
import { formatDate } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { dayEvents, measured, partTime } from './view-state.js';

// The chart accepts individual observations as one-point buckets. Break
// lines at recorded loss, without adding a carry-in or the current value.
function chargeCurve(view: CalendarView): Series {
  const segments: Point[][] = [];
  for (const { created_at: at, value } of view.signals.soc_percent.history) {
    if (value === null) continue;
    const segment = segments.at(-1);
    const previous = segment?.at(-1);
    const point = { at, min: value, max: value, last: value, count: 1 };
    if (
      segment === undefined ||
      previous === undefined ||
      gapBetween(view.gaps.items, Date.parse(previous.at), Date.parse(at))
    ) {
      segments.push([point]);
    } else {
      segment.push(point);
    }
  }
  return {
    unit: { symbol: 'percent', source: 'documented' },
    segments,
    carry_in: null,
    excluded: { invalid_marker: 0, not_numeric: 0 },
  };
}

export function DayView({ view, day }: { readonly view: CalendarView; readonly day: CalendarDay }) {
  const events = dayEvents(day, view.journal.items);
  return (
    <>
      <TimeSeriesChart
        key={day.date}
        title={fi.chartSocTitle}
        subtitle={fi.dayCurve(formatDate(Date.parse(day.from)))}
        series={chargeCurve(view)}
        gaps={view.gaps.items}
        gapsTruncated={view.gaps.truncated}
        restarts={null}
        fromMs={Date.parse(day.from)}
        toMs={Date.parse(day.to)}
        bucketSeconds={null}
        generatedAtMs={Date.parse(view.generated_at)}
        fixedDomain={null}
        tone="primary"
        size="large"
      />
      <section className="events daily-events" aria-labelledby="daily-title">
        <h2 id="daily-title">{fi.dayEvents}</h2>
        <p className="events-note">{fi.dayParts}</p>
        {events.length === 0 ? <p>{fi.noDayEvents}</p> : null}
        <ol>
          {events.map((item) => {
            const { event, part } = item;
            const v = part.values;
            return (
              <li key={event.kind + event.start}>
                <span className={event.kind}>{fi.kind[event.kind]}</span>
                <span>
                  {partTime(item, day)}
                  {event.start !== part.from ? <small>{fi.fromEarlier}</small> : null}
                  {event.end !== null && event.end !== part.to ? <small>{fi.continues}</small> : null}
                  {event.data_loss ? <small className="day-loss">{fi.loss}</small> : null}
                </span>
                <span>{event.kind === 'drive' ? measured(v.distance_km, 'km') : null}</span>
                <span>{v.energy_change_kwh === null ? fi.incomplete : measured(v.energy_change_kwh, 'kWh', true)}</span>
              </li>
            );
          })}
        </ol>
      </section>
    </>
  );
}
