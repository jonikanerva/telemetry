import './efficiency.css';
import { useState, type CSSProperties } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { Drive } from 'telemetry-web-api-client';
import { consumptionQuery } from '../consumption/consumption-query.js';
import { Glyph } from './Glyph.js';
import { EnergyPage, Feedback, Range, keys } from './Shared.js';
import { adjust, dates, day, mile, reach, show, useJournal, useToday } from './data.js';
import { tickDate, usePeriod } from './reports.js';
import { useInspection } from './inspect.js';

const dimensions = { temp: 'Lämpötila', time: 'Aika', speed: 'Keskinopeus', length: 'Matkan pituus' };
type Dimension = keyof typeof dimensions;
const modes: Dimension[] = ['temp', 'time', 'speed', 'length'];
export function meanUse(rows: readonly Drive[], capacity: number | null) {
  let temp = 0,
    countTemp = 0;
  let km = 0,
    energy = 0,
    n = 0;
  for (const d of rows) {
    if (d.end === null || d.consumption === null || d.distance === null || d.energy_used === null || d.data_loss)
      continue;
    km += d.distance * mile;
    energy += d.energy_used;
    if (d.mean_outside_temp !== null) {
      temp += d.mean_outside_temp;
      countTemp++;
    }
    n++;
  }
  const wh = km > 0 ? (energy * 1000) / km : null;
  return {
    km,
    wh,
    n,
    outside: countTemp ? temp / countTemp : null,
    range: reach(capacity === null ? null : capacity * 0.6, wh),
  };
}
type Summary = ReturnType<typeof meanUse>;
interface Group extends Summary {
  short: string;
  label: string;
  color: string;
}
const colors = ['#8cbcfc', '#80d7fb', '#76e4e6', '#7fefcf', '#a5e8ae', '#e1df93', '#ffca7c', '#ffab76'];
const mint = '#82ead5';
const count = (s: Summary) => String(s.n) + (s.n === 1 ? ' ajo' : ' ajoa') + ' · ' + show(s.km, 'km', 0);
const unit = (kind: Dimension) => (kind === 'temp' ? '°C' : kind === 'speed' ? 'km/h' : kind === 'length' ? 'km' : '');

function numericGroups(rows: Drive[], kind: 'temp' | 'speed', capacity: number | null) {
  const buckets = new Map<number, Drive[]>();
  for (const d of rows) {
    const n = kind === 'temp' ? d.mean_outside_temp : d.mean_speed;
    if (n === null || n < -70 || n > 250) continue;
    const center = 5 * Math.round(n / 5);
    const items = buckets.get(center) ?? [];
    items.push(d);
    buckets.set(center, items);
  }
  const result: Group[] = [];
  const max = Math.max(...buckets.keys());
  for (let i = Math.min(...buckets.keys()); i <= max; i += 5) {
    const color = kind === 'temp' ? (colors[Math.min(colors.length - 1, Math.max(0, i / 5 + 2))] ?? mint) : mint;
    result.push({
      ...meanUse(buckets.get(i) ?? [], capacity),
      short: show(i),
      label: show(kind === 'speed' ? Math.max(0, i - 2.5) : i - 2.5) + '…' + show(i + 2.5, unit(kind)),
      color,
    });
  }
  return result;
}
function byLength(rows: Drive[], capacity: number | null) {
  const cuts = [1, 10, 15, 20, 25, 30, 40, 60, 100, 150, 200, 300, 500];
  const result = cuts.map((low, i) => {
    const high = cuts[i + 1] ?? Infinity;
    const group = rows.filter((d) => d.distance !== null && d.distance * mile >= low && d.distance * mile < high);
    const short = high === Infinity ? String(low) + '+' : String(low) + '–' + String(high);
    return { ...meanUse(group, capacity), short, label: short + ' km', color: mint };
  });
  return result.slice(
    result.findIndex((r) => r.n),
    result.findLastIndex((r) => r.n) + 1,
  );
}
function byTime(rows: Drive[], period: number, from: string, to: string, capacity: number | null) {
  const bin = (date: string) =>
    period === 365
      ? date.slice(0, 7)
      : period >= 30
        ? adjust(date, -((new Date(date + 'T00:00:00Z').getUTCDay() + 6) % 7))
        : date;
  const calendar = Map.groupBy(
    Array.from({ length: period + 1 }, (_, i) => adjust(to, -i))
      .filter((date) => date >= from)
      .reverse(),
    bin,
  );
  const groups = Map.groupBy(rows, (d) => bin(day(d.start)));
  return Array.from(calendar, ([key, days]) => {
    const first = days[0] ?? key,
      last = days.at(-1) ?? key;
    const stats = meanUse(groups.get(key) ?? [], capacity);
    return {
      ...stats,
      short: tickDate(first, period, first === from || last === to),
      label: dates(first, last),
      color: mint,
    };
  });
}
function ticks(i: number, n: number, kind: Dimension) {
  const max = kind === 'length' ? [10, 7, 6] : kind === 'time' ? [13, 7, 4] : [13, 10, 8];
  return ['wide', 'mid', 'compact']
    .map((cls, k) => {
      const every = Math.max(1, Math.ceil((n - 1) / ((max[k] ?? 6) - 1)));
      const showTick =
        i === 0 || i === n - 1 || (i % every === 0 && n - 1 - i >= Math.max(1, Math.floor(every * 0.65)));
      return showTick ? 'ef-tick-' + cls : '';
    })
    .join(' ');
}
function Line({
  groups,
  kind,
  metric,
}: {
  readonly groups: Group[];
  readonly kind: Dimension;
  readonly metric: 'wh' | 'range';
}) {
  const cursor = useInspection(groups.length);
  const values = groups.flatMap((g) => g[metric] ?? []);
  if (!values.length) return <Feedback kind="empty">Tähän vertailuun ei ole riittävästi mittauksia.</Feedback>;
  const top = Math.max(...values),
    bottom = Math.min(...values);
  const step =
    [20, 25, 30, 40, 50, 75, 100, 150, 200, 250, 500, 1000].find((n) => n * 4 >= top - bottom) ??
    Math.ceil((top - bottom) / 4000) * 1000;
  const low = Math.floor((bottom - step * 0.32) / step) * step,
    high = Math.max(low + step * 3, Math.ceil((top + step * 0.5) / step) * step);
  const y = (v: number) => (100 * (high - v)) / (high - low),
    x = (i: number) => (i + 0.5) / groups.length;
  const suffix = unit(kind),
    axis = metric === 'wh' ? 'Wh/km' : 'km';
  const parts: string[] = [];
  let join = false;
  groups.forEach((g, i) => {
    const v = g[metric];
    if (v === null) {
      join = false;
      return;
    }
    const point = String(1000 * x(i)) + ' ' + String(y(v));
    if (join) parts[parts.length - 1] = (parts.at(-1) ?? '') + ' L' + point;
    else parts.push('M' + point);
    join = true;
  });
  const selected = cursor.active !== null ? groups[cursor.active] : undefined;
  const n = groups.length;
  return (
    <div
      className="ef-plot"
      data-ef-kind={kind}
      data-ef-size={n > 14 ? 'dense' : n > 8 ? 'medium' : 'regular'}
      data-fixed={cursor.pinned !== null}
    >
      <div className="ef-grid" aria-hidden="true">
        <span className="ef-y-unit">{axis}</span>
        {Array.from({ length: 1 + Math.round((high - low) / step) }, (_, i) => high - i * step).map((t) => (
          <div key={t} className="ef-rule" style={{ top: String(y(t)) + '%' }}>
            <span>{show(t)}</span>
          </div>
        ))}
        <span className="ef-x-unit">{suffix}</span>
      </div>
      <svg className="ef-shape" aria-hidden="true" viewBox="0 0 1000 100" preserveAspectRatio="none">
        <defs>
          <linearGradient id="ef-colors" gradientUnits="userSpaceOnUse" x1={0} x2={1000} y1={0} y2={0}>
            {groups.map((g, i) => (
              <stop key={g.label} offset={x(i)} stopColor={g.color} />
            ))}
          </linearGradient>
          <linearGradient id="ef-wash" x1="0" x2="0" y1="0" y2="1">
            <stop stopColor="white" stopOpacity=".23" />
            <stop offset="1" stopColor="white" stopOpacity=".01" />
          </linearGradient>
          <mask id="ef-fade" maskUnits="userSpaceOnUse" x="0" y="0" width="1000" height="100">
            <rect width="1000" height="100" fill="url(#ef-wash)" />
          </mask>
        </defs>
        {parts.map((d) => (
          <g key={d}>
            <path d={d + ' V100 H' + d.slice(1, d.indexOf(' ')) + ' Z'} fill="url(#ef-colors)" mask="url(#ef-fade)" />
            <path
              d={d}
              fill="none"
              stroke="url(#ef-colors)"
              strokeWidth="2.7"
              strokeLinejoin="round"
              vectorEffect="non-scaling-stroke"
            />
          </g>
        ))}
      </svg>
      <div className="ef-bins" role="group" aria-label={dimensions[kind]} {...cursor.group}>
        {groups.map((g, i) => {
          const v = g[metric],
            sparse = g.n < 3;
          const style: CSSProperties & { '--ef-y': string; '--ef-c': string } = {
            '--ef-y': String(v === null ? 100 : y(v)) + '%',
            '--ef-c': g.color,
          };
          const cls = [
            'ef-bin',
            v === null ? 'ef-missing' : sparse ? 'ef-sparse' : '',
            i === cursor.active ? 'is-target' : '',
          ].join(' ');
          return (
            <button key={g.label} {...cursor.item(i)} style={style} className={cls}>
              <span className="visually-hidden">
                {g.label +
                  ', ' +
                  (g.n ? count(g) + ', ' + show(g.wh, 'Wh/km', 0) + ', arvio ' + show(g.range, 'km', 0) : 'ei ajoja')}
              </span>
              {kind === 'time' && g.n > 0 && (
                <span className="visually-hidden">
                  {g.outside === null ? 'Ei lämpötilatietoa' : 'Keskilämpötila ' + show(g.outside, '°C')}
                </span>
              )}
              <span className="ef-guide" />
              {v !== null && (
                <>
                  <span className="ef-point" />
                  <span className="ef-value">{show(v, '', 0)}</span>
                  {sparse && n <= 8 && kind !== 'time' && (
                    <span className="ef-tiny">{g.n === 1 ? '1 ajo' : '2 ajoa'}</span>
                  )}
                </>
              )}
              <span className={'ef-tick ' + ticks(i, n, kind)}>
                {g.short}
                {suffix && <span className="ef-tick-unit"> {suffix}</span>}
              </span>
            </button>
          );
        })}
      </div>
      {selected && cursor.active !== null && (
        <div
          className={
            'ef-tip' +
            (x(cursor.active) > 0.5 ? ' ef-tip-start' : '') +
            (y(selected[metric] ?? 0) < 54 ? ' ef-tip-below' : '')
          }
          style={{ '--tip-hue': selected.color, '--pin': String(x(cursor.active) * 100) + '%' } as CSSProperties}
        >
          <div className="ef-tip-name">{selected.label}</div>
          {selected.n > 0 && (
            <div className="ef-pair">
              <b>{show(selected.wh, 'Wh/km', 0)}</b>
              <span>
                {selected.range !== null ? '≈ ' : ''}
                {show(selected.range, 'km', 0)}
              </span>
            </div>
          )}
          <div className="ef-tip-sample">{selected.n ? count(selected) : 'Ei ajoja'}</div>
          {kind === 'time' && selected.n > 0 && (
            <div className="ef-tip-sample">
              {selected.outside === null ? 'Ei lämpötilatietoa' : 'Keskilämpötila ' + show(selected.outside, '°C')}
            </div>
          )}
          {cursor.pinned !== null && (
            <button type="button" data-ef-dismiss="" aria-label="Sulje ryhmän tiedot" onClick={cursor.clear}>
              <Glyph name="close" size={17} />
            </button>
          )}
        </div>
      )}
    </div>
  );
}

export function Efficiency() {
  const { period, choose } = usePeriod(365);
  const [metric, change] = useState<'wh' | 'range'>('wh'),
    [kind, group] = useState<Dimension>('temp'),
    [help, toggle] = useState(false);
  const query = useQuery(consumptionQuery(keys[period || 365]));
  const today = useToday(),
    journal = useJournal(today, 30);
  const capacity = journal.data?.capacity ?? null;
  const view = query.data;
  const rows = view?.drives.filter((r) => r.consumption !== null && !r.data_loss && r.end !== null) ?? [];
  const summary = meanUse(rows, capacity);
  const first = view ? day(view.range.from) : today,
    last = view ? day(view.range.to) : today;
  const groups =
    kind === 'time'
      ? byTime(rows, period, first, last, capacity)
      : kind === 'length'
        ? byLength(rows, capacity)
        : numericGroups(rows, kind, capacity);
  const covered = groups.reduce((n, g) => n + g.n, 0);
  return (
    <EnergyPage className="efficiency-page">
      <div className="ef-overview">
        <div className="ef-metrics" role="group" aria-label="Valitse kaavion mittari">
          <button
            className="ef-measure"
            type="button"
            aria-pressed={metric === 'wh' || summary.range === null}
            onClick={() => {
              change('wh');
            }}
          >
            <span className="ef-label">Keskikulutus</span>
            <strong>
              {show(summary.wh, '', 0)} <small>Wh/km</small>
            </strong>
          </button>
          {summary.range !== null && (
            <div className="ef-estimate">
              <button
                className="ef-measure"
                type="button"
                aria-pressed={metric === 'range'}
                onClick={() => {
                  change('range');
                }}
              >
                <span className="ef-label">
                  <Glyph name="battery" size={19} />
                  80 → 20 %
                </span>
                <strong>
                  <span className="ef-approx">≈</span>
                  {show(summary.range, '', 0)} <small>km</small>
                </strong>
              </button>
              <button
                type="button"
                data-ef-info=""
                aria-label="Miten ajomatka on arvioitu?"
                aria-expanded={help}
                onClick={() => {
                  toggle(!help);
                }}
              >
                <Glyph name="info" size={18} />
              </button>
            </div>
          )}
        </div>
        <div className="ef-span">
          <Range value={period} choose={choose} />
          <span className="ef-dates">{dates(first, last)}</span>
        </div>
        {summary.range !== null && help && (
          <div className="ef-help">
            Auton viimeisten 30 päivän mittausten perusteella varausta 80–20 % vastaa noin{' '}
            {show((capacity ?? 0) * 0.6, 'kWh')}. Ajomatka perustuu ryhmän ajokulutukseen ilman pysäköintiä ja
            lataushäviöitä.
          </div>
        )}
      </div>
      {query.isError ? (
        <Feedback
          kind="error"
          retry={() => {
            void query.refetch();
          }}
        />
      ) : query.isPending ? (
        <Feedback kind="loading" />
      ) : (
        <section className="ef-figure">
          <div className="ef-controls">
            <div role="group" className="ef-choices" aria-label="Ryhmittele ajot">
              {modes.map((k) => (
                <button
                  type="button"
                  key={k}
                  aria-pressed={kind === k}
                  onClick={() => {
                    group(k);
                  }}
                >
                  {dimensions[k]}
                </button>
              ))}
            </div>
            <span className="ef-count">
              {count(summary)}
              {covered < summary.n && <span>{covered} mukana kaaviossa</span>}
            </span>
          </div>
          <Line
            key={kind + String(period)}
            groups={groups}
            kind={kind}
            metric={summary.range === null ? 'wh' : metric}
          />
        </section>
      )}
      {view?.truncated || view?.gaps.truncated || view?.gaps.items.length || view?.totals.drives_with_data_loss ? (
        <Feedback kind="partial" />
      ) : null}
    </EnergyPage>
  );
}
