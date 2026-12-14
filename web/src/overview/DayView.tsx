import type { CalendarDay, CalendarKind, CalendarView, Point, Series } from 'telemetry-web-api-client';
import { TimeSeriesChart } from '../chart/TimeSeriesChart.js';
import { gapBetween } from '../chart/geometry.js';
import { formatDate } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { dayEvents, partTime } from './view-state.js';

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

export function DayView({
  view,
  day,
  kind,
}: {
  readonly view: CalendarView;
  readonly day: CalendarDay;
  readonly kind: CalendarKind | undefined;
}) {
  const events = dayEvents(day, view.journal.items)
    .filter(({ event }) => !kind || event.kind === kind)
    .map((item) => ({
      kind: item.event.kind,
      from: item.part.from,
      to: item.event.state === 'end_unknown' ? item.part.from : item.part.to,
      label: fi.kind[item.event.kind] + ' ' + partTime(item, day),
    }));
  return (
    <TimeSeriesChart
      activities={events}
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
  );
}
