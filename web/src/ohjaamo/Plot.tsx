import './plot.css';
import { useId, useMemo, useState, type PointerEvent } from 'react';
import { formatClock, formatDayMonth, formatNumber } from '../format/format.js';
import { Feedback } from './Shared.js';
import { Glyph, type SymbolName } from './Glyph.js';
function nearestIndex(times: readonly number[], ms: number) {
  let left = 0,
    right = times.length - 1;
  while (left < right) {
    const mid = Math.floor((left + right) / 2);
    if ((times[mid] ?? ms) < ms) left = mid + 1;
    else right = mid;
  }
  return left > 0 && ms - (times[left - 1] ?? ms) < (times[left] ?? ms) - ms ? left - 1 : left;
}

export type Dot = {
  at: number;
  value: number | null;
  join?: boolean;
  charging?: boolean;
  end?: number;
  low?: number;
  high?: number;
};
// Intervals are left-closed, right-open. The last plotted endpoint still
// belongs to its final interval. Do not snap across an unmeasured gap.
export function probeTime(times: readonly number[], intervals: readonly Dot[], at: number) {
  if (!intervals.length) return times[nearestIndex(times, at)] ?? null;
  const last = intervals.at(-1);
  const interval = intervals.find(
    (p) => p.at <= at && p.end !== undefined && (at < p.end || (at === p.end && p === last)),
  );
  return interval && interval.value !== null ? interval.at : null;
}

export type Track = {
  title: string;
  color: string;
  dots: readonly Dot[];
  extend?: boolean;
  // The readout of a plot with several tracks, whose samples have
  // different times. Null means no reliable reading.
  read?: (at: number) => number | null;
};
type Props = {
  readonly title: string;
  readonly tracks: readonly Track[];
  readonly unit: string;
  readonly from: number;
  readonly to: number;
  readonly range?: readonly [number, number];
  readonly cursor?: number;
  readonly select?: (ms: number) => void;
  readonly bars?: boolean;
  readonly ticks?: readonly { x: number; label: string }[];
  readonly bands?: readonly { from: number; to: number }[];
  readonly guides?: readonly { at: number; label: string; icon: SymbolName }[];
  readonly labels?: readonly { at: number; value: number; label: string }[];
  readonly highlightGain?: boolean;
  readonly reference?: number;
};
const w = 1000,
  h = 180;
function numbers(points: readonly Dot[]) {
  return points.flatMap((p) => (p.value === null ? [] : [p.low ?? p.value, p.high ?? p.value]));
}

// Close each measured interval separately so a gap in the line also
// interrupts the fill. Both the parking thumbnails and full plots use it.
export function ChargeArea({
  dots,
  x,
  y,
  height,
}: {
  readonly dots: readonly Dot[];
  readonly x: (at: number) => number;
  readonly y: (value: number) => number;
  readonly height: number;
}) {
  const id = useId();
  let area = '',
    charging = '';
  for (const [i, dot] of dots.entries()) {
    const prev = dots[i - 1];
    if (dot.join === false || dot.value === null || prev?.value == null) continue;
    const a = String(x(prev.at)),
      b = String(x(dot.at));
    area +=
      'M' +
      a +
      ' ' +
      String(height) +
      'V' +
      String(y(prev.value)) +
      'L' +
      b +
      ' ' +
      String(y(dot.value)) +
      'V' +
      String(height) +
      'Z';
    if (dot.charging) charging += 'M' + a + ' 0H' + b + 'V' + String(height) + 'H' + a + 'Z';
  }
  if (!area) return null;
  return (
    <g className="charge-area">
      <defs>
        <linearGradient id={id} x1={0} x2={0} y1={0} y2={height} gradientUnits="userSpaceOnUse">
          <stop stopColor="#6ce2d2" stopOpacity=".24" />
          <stop offset="1" stopColor="#4ab7cb" stopOpacity="0" />
        </linearGradient>
      </defs>
      <path d={area} fill={'url(#' + id + ')'} />
      {charging && <path d={charging} fill="#ffbf6412" />}
    </g>
  );
}

function trace(track: Track, x: (v: number) => number, y: (v: number) => number, highlight: boolean) {
  let line = '',
    up = '',
    prior: Dot | undefined,
    bands = '';
  for (const d of track.dots) {
    if (d.value === null) {
      prior = undefined;
      continue;
    }
    const join = prior && d.join !== false;
    const xx = String(x(d.at)),
      yy = String(y(d.value));
    if (d.low !== undefined && d.high !== undefined)
      bands += 'M' + xx + ' ' + String(y(d.low)) + 'V' + String(y(d.high));
    if (join && highlight && d.charging === true && prior && prior.value !== null) {
      up += 'M' + String(x(prior.at)) + ' ' + String(y(prior.value)) + 'L' + xx + ' ' + yy;
    }
    if (!line && track.extend) line = 'M0 ' + yy + 'H' + xx;
    else line += (join ? 'L' : 'M') + xx + ' ' + yy + 'h0';
    if (d.end !== undefined) line += 'H' + String(x(d.end));
    prior = d;
  }
  if (line && track.extend) line += 'H' + String(w);
  return (
    <g
      key={track.title}
      fill="none"
      stroke={track.color}
      strokeWidth="2.6"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {bands && <path d={bands} strokeWidth="5" opacity=".65" vectorEffect="non-scaling-stroke" />}
      <path className="series-line" d={line} vectorEffect="non-scaling-stroke" />
      {up && <path d={up} stroke="var(--amber)" strokeWidth="3" vectorEffect="non-scaling-stroke" />}
    </g>
  );
}
export function Plot({
  title,
  tracks,
  unit,
  from,
  to,
  range,
  cursor,
  select,
  bars = false,
  ticks,
  bands,
  guides,
  labels,
  highlightGain = false,
  reference,
}: Props) {
  const [active, setActive] = useState<number | 'gap' | null>(null);
  const help = useId();
  const times = useMemo(
    () =>
      [...new Set(tracks.flatMap((t) => t.dots.filter((d) => d.value !== null).map((d) => d.at)))].sort(
        (a, b) => a - b,
      ),
    [tracks],
  );
  const intervals = useMemo(
    () => tracks.flatMap((s) => s.dots.filter((d) => d.end !== undefined)).sort((a, b) => a.at - b.at),
    [tracks],
  );
  const values = tracks.flatMap((s) => numbers(s.dots));
  if (!times.length || !values.length || to <= from) return <Feedback kind="empty">Ei mitattuja arvoja.</Feedback>;
  let min = range?.[0] ?? values.reduce((n, v) => Math.min(n, v), Infinity);
  let max = range?.[1] ?? values.reduce((n, v) => Math.max(n, v), -Infinity);
  if (reference !== undefined) max = Math.max(max, reference);
  if (bars) {
    min = Math.min(0, min);
    max = Math.max(0, max);
  }
  if (max === min) {
    max += 1;
    min -= 1;
  }
  const pad = range ? 0 : (max - min) * 0.09;
  min -= pad;
  max += pad;
  if (unit === '%' || unit === 'km/h' || unit === 'kW') min = Math.max(0, min);
  if (unit === '%') max = Math.min(100, max);
  if (max === min) max = min + 1;
  const tickPrecision = unit === 'kWh' ? 2 : max - min < 2 ? 2 : max - min < 8 || unit === 'kW' ? 1 : 0;
  const x = (t: number) => Math.min(w, Math.max(0, ((t - from) / (to - from)) * w));
  const y = (v: number) => Math.min(h, Math.max(0, ((max - v) / (max - min)) * h));
  const target = cursor ?? (typeof active === 'number' ? active : to);
  const observed = probeTime(times, intervals, target);
  const index = nearestIndex(times, observed ?? target);
  const ms = times[index] ?? from;
  const label = (v: number) => formatNumber(v, unit === 'kWh' ? 2 : unit === 'kW' ? 1 : 0) + (unit ? ' ' + unit : '');
  const clock = (at: number) => (to - from > 86400000 ? formatDayMonth(at) + ' ' : '') + formatClock(at);
  const several = tracks.length > 1;
  const readings = tracks.flatMap(({ title, color, dots, read }) => {
    if (several) {
      const value = read?.(ms) ?? null;
      return [{ title, color, text: value === null ? '–' : label(value) }];
    }
    const dot = dots.find((d) => d.at === ms);
    if (!dot || dot.value === null) return [];
    const text =
      dot.low !== undefined && dot.high !== undefined && dot.low !== dot.high
        ? formatNumber(dot.low) + '–' + label(dot.high)
        : label(dot.value);
    return [{ title, color, text }];
  });
  const position = x(ms) / 10;
  function choose(i: number) {
    const t = times[Math.max(0, Math.min(i, times.length - 1))];
    if (t !== undefined) {
      setActive(t);
      select?.(t);
    }
  }
  function point(e: PointerEvent<HTMLDivElement>) {
    const r = e.currentTarget.getBoundingClientRect();
    const at = from + ((to - from) * (e.clientX - r.left)) / r.width;
    const chosen = probeTime(times, intervals, at);
    if (chosen === null) {
      setActive('gap');
      return;
    }
    choose(nearestIndex(times, chosen));
  }
  const labelsX =
    ticks ??
    (highlightGain && to - from < 86400000 ? [0, 0.25, 0.5, 0.75, 1] : [0, 0.5, 1]).map((f) => ({
      x: f,
      label: clock(from + (to - from) * f),
    }));
  const rows = range && highlightGain ? [0, 0.2, 0.4, 0.6, 0.8, 1] : [0, 0.5, 1];
  const level = highlightGain ? tracks[0]?.dots.at(-1) : null;
  return (
    <div className="plot-shell">
      <div
        className="series-plot"
        role="slider"
        tabIndex={0}
        aria-label={title}
        aria-valuemin={0}
        aria-valuemax={times.length - 1}
        aria-valuenow={index}
        aria-valuetext={
          active === 'gap' || (observed === null && cursor !== undefined)
            ? 'Ei mittausta'
            : [clock(ms), ...readings.map((r) => (several ? r.title + ' ' : '') + r.text)].join(', ')
        }
        aria-describedby={help}
        onPointerDown={point}
        onPointerMove={point}
        onPointerLeave={(e) => {
          if (e.pointerType !== 'touch') setActive(null);
        }}
        onPointerCancel={() => {
          setActive(null);
        }}
        onBlur={() => {
          setActive(null);
        }}
        onFocus={(event) => {
          if (event.currentTarget.matches(':focus-visible')) setActive(ms);
        }}
        onKeyDown={(e) => {
          switch (e.key) {
            case 'ArrowLeft':
            case 'ArrowDown':
              choose(index - 1);
              break;
            case 'ArrowRight':
            case 'ArrowUp':
              choose(index + 1);
              break;
            case 'Home':
              choose(0);
              break;
            case 'End':
              choose(times.length - 1);
              break;
            default:
              return;
          }
          e.preventDefault();
        }}
      >
        <svg viewBox="0 0 1000 180" preserveAspectRatio="none" aria-hidden="true">
          {bands?.map((b) => (
            <rect
              key={b.from}
              className="plot-band"
              x={x(b.from)}
              width={Math.max(2, x(b.to) - x(b.from))}
              y={0}
              height={h}
              fill="var(--amber)"
              opacity=".22"
            />
          ))}
          {highlightGain && tracks[0] && <ChargeArea dots={tracks[0].dots} x={x} y={y} height={h} />}
          {rows.map((row) => (
            <line
              key={row}
              x1={0}
              x2={w}
              y1={row * h}
              y2={row * h}
              stroke="#b3d2e838"
              strokeDasharray="4 5"
              vectorEffect="non-scaling-stroke"
            />
          ))}
          {reference !== undefined && (
            <path
              d={'M0 ' + String(y(reference)) + 'H1000'}
              stroke="#a9c7d7"
              strokeDasharray="5 6"
              vectorEffect="non-scaling-stroke"
            />
          )}
          {bars
            ? tracks.flatMap((t) =>
                t.dots.map((d) =>
                  d.value === null ? null : (
                    <rect
                      key={t.title + String(d.at)}
                      x={x(d.at)}
                      width={Math.max(0.5, x(d.end ?? d.at) - x(d.at) - 1)}
                      y={Math.min(y(0), y(d.value))}
                      height={Math.max(0.7, Math.abs(y(d.value) - y(0)))}
                      rx={2}
                      fill={d.value >= 0 ? t.color : 'var(--amber)'}
                    />
                  ),
                ),
              )
            : tracks.map((t) => trace(t, x, y, highlightGain))}
        </svg>
        {level?.value != null && level.low === undefined && (
          <i
            className="plot-end"
            aria-hidden="true"
            style={{ left: String(x(level.at) / 10) + '%', top: String((100 * y(level.value)) / h) + '%' }}
          />
        )}
        {rows.map((r) => (
          <span className="plot-y" key={r} style={{ top: String(100 * r) + '%' }}>
            {formatNumber(max - r * (max - min), tickPrecision)}
            {unit === '%' ? ' %' : ''}
          </span>
        ))}
        {labelsX.map((t) => (
          <span
            className={t.x === 0.25 || t.x === 0.75 ? 'plot-x quarter' : 'plot-x'}
            key={t.x}
            style={{ left: String(t.x * 100) + '%', transform: 'translateX(' + String(-100 * t.x) + '%)' }}
          >
            {t.label}
          </span>
        ))}
        {labels?.map((l) => (
          <span
            key={l.at}
            className="plot-label"
            style={{ left: String(x(l.at) / 10) + '%', top: String((y(l.value) / h) * 100) + '%' }}
          >
            {l.label}
          </span>
        ))}
        {guides?.map((g) => (
          <span
            key={g.label + String(g.at)}
            className="plot-guide"
            style={{ left: String(x(g.at) / 10) + '%' }}
            title={g.label}
          >
            <Glyph name={g.icon} size={16} />
          </span>
        ))}
        {typeof active === 'number' && (cursor === undefined || observed !== null) && (
          <div className={'plot-probe' + (position > 50 ? ' flip' : '')} style={{ left: String(position) + '%' }}>
            <span>
              <b>{clock(ms)}</b>
              {readings.map((r) =>
                several ? (
                  <span className="plot-reading" key={r.title}>
                    <i style={{ background: r.color }} />
                    <span>{r.title}</span>
                    <strong>{r.text}</strong>
                  </span>
                ) : (
                  <span key={r.title}>{r.text}</span>
                ),
              )}
            </span>
          </div>
        )}
      </div>
      <span className="visually-hidden" id={help}>
        Nuolinäppäimillä voit selata havaintoja. {unit}
      </span>
    </div>
  );
}
