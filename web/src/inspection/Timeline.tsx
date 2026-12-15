import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { KeyboardEvent, PointerEvent } from 'react';
import type { DriveView } from 'telemetry-web-api-client';
import { formatNumber, formatSigned } from '../format/format.js';
import { Route } from '../route/Route.js';
import { fi } from '../i18n/fi.js';
import { preciseClock } from '../overview/view-state.js';
import { channels, nearby, trace } from './trace.js';
import type { Field } from './trace.js';

const groups = {
  motion: ['speed_kmh', 'soc_percent', 'energy_kwh'],
  temperature: ['inside_c', 'outside_c', 'module_max_c', 'module_min_c'],
  before: ['inside_c', 'energy_kwh', 'soc_percent', 'module_max_c', 'module_min_c', 'outside_c'],
} as const;
export type Group = keyof typeof groups;

type Props = { readonly view: DriveView; readonly group: Group };

function clock(ms: number) {
  return preciseClock.format(ms);
}

export function Timeline({ view, group }: Props) {
  const before = group === 'before';
  const from = Date.parse(before ? view.from : view.start);
  const to = Date.parse(before ? view.start : view.end) - (before ? 1 : 0);
  const last = Math.max(from, to);
  const rows = before ? view.before : view.during;
  const [selected, setSelected] = useState(from);
  const [playing, setPlaying] = useState(false);
  const select = useCallback((value: number) => {
    setPlaying(false);
    setSelected(value);
  }, []);
  const startTime = useRef(from);
  useEffect(() => {
    if (!playing) return;
    const began = performance.now();
    let frame = 0;
    const stop = () => {
      setPlaying(false);
    };
    const step = (now: number) => {
      const next = Math.min(last, startTime.current + Math.round(Math.max(0, now - began) * 30));
      setSelected(next);
      if (next === last) stop();
      else frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    document.addEventListener('visibilitychange', stop);
    return () => {
      cancelAnimationFrame(frame);
      document.removeEventListener('visibilitychange', stop);
    };
  }, [playing, last]);
  const drag = useRef<{ id: number; previous: number } | null>(null);
  const time = Math.max(from, Math.min(last, selected));
  const plots = useMemo(
    () =>
      groups[group].map((field: Field) => ({
        field,
        graph: trace(rows[field], field, view.gaps, from, last),
      })),
    [rows, group, view.gaps, from, last],
  );
  const readings = plots.map(({ field, graph }) => {
    const { label, unit, near } = channels[field];
    const point = nearby(rows[field], time, field, view.gaps);
    const value = point === null ? null : formatNumber(point.value, field === 'energy_kwh' ? 2 : 1) + ' ' + unit;
    const source =
      point === null
        ? null
        : clock(point.time) + (point.time === time ? '' : ' · ' + formatSigned((point.time - time) / 1000, 1) + ' s');
    return { field, graph, label, unit, near, point, value, source };
  });
  const choose = (event: PointerEvent<SVGSVGElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (event.clientX - box.left) / box.width));
    select(from + Math.round(ratio * (last - from)));
  };
  const key = (e: KeyboardEvent<HTMLInputElement>) => {
    const next = e.key === 'ArrowRight' || e.key === 'ArrowUp';
    if (next || e.key === 'ArrowLeft' || e.key === 'ArrowDown') {
      e.preventDefault();
      select(Math.max(from, Math.min(last, time + (next ? 1 : -1) * (e.shiftKey ? 10000 : 1000))));
    }
  };
  const readout = readings.map(
    (r) => r.label + ' ' + (r.value === null ? fi.inspectMissing : r.value + ' ' + (r.source ?? '')),
  );
  return (
    <div className="inspection-timeline">
      {before ? null : <Route view={view} time={time} select={select} />}
      <div className="inspection-control">
        <div>
          <small>{fi.inspectAt}</small>
          <strong>{clock(time)}</strong>
          {!before ? (
            <button
              className="route-play"
              type="button"
              onClick={() => {
                startTime.current = time >= last ? from : time;
                setPlaying(!playing);
              }}
            >
              {playing ? fi.routePause : fi.routePlay}
            </button>
          ) : null}
        </div>
        <div>
          <input
            type="range"
            min={0}
            max={last - from}
            step={1}
            value={time - from}
            aria-label={fi.inspectCursor}
            aria-valuetext={[clock(time), ...readout].join(', ')}
            onKeyDown={key}
            onChange={(e) => {
              select(from + e.currentTarget.valueAsNumber);
            }}
          />
          <div className="inspection-ends">
            <span>{clock(from)}</span>
            <span>{clock(last)}</span>
          </div>
        </div>
      </div>
      {readings.map(({ field, graph, label, unit, near, point, value, source }) =>
        graph === null ? (
          <div key={field} className="inspection-empty" data-channel={field}>
            <h4>{label}</h4>
            <small>{fi.inspectEmpty}</small>
          </div>
        ) : (
          <div key={field} className="inspection-lane" data-channel={field}>
            <div className="inspection-readout">
              <h4>{label}</h4>
              <strong>{value ?? fi.notYet}</strong>
              <small>{source ?? fi.inspectMissing}</small>
              <small>{fi.inspectRadius(near)}</small>
            </div>
            <div className="inspection-trace">
              <svg
                viewBox="0 0 1000 100"
                preserveAspectRatio="none"
                role="img"
                aria-label={label}
                onPointerDown={(e) => {
                  if (!e.isPrimary || e.button !== 0) return;
                  drag.current = { id: e.pointerId, previous: time };
                  e.currentTarget.setPointerCapture(e.pointerId);
                  choose(e);
                }}
                onPointerMove={(e) => {
                  if (e.pointerType === 'mouse' || drag.current?.id === e.pointerId) choose(e);
                }}
                onPointerUp={(e) => {
                  if (drag.current?.id === e.pointerId) {
                    drag.current = null;
                    choose(e);
                  }
                }}
                onPointerCancel={(e) => {
                  if (drag.current?.id === e.pointerId) {
                    select(drag.current.previous);
                    drag.current = null;
                  }
                }}
              >
                <path d="M0 50H1000 M250 0V100 M500 0V100 M750 0V100" className="inspection-grid" />
                <path d={graph.path} className="inspection-line" />
                <line x1={graph.x(time)} x2={graph.x(time)} y1="0" y2="100" className="inspection-cursor" />
                {point !== null ? (
                  <line
                    x1={graph.x(point.time)}
                    x2={graph.x(point.time)}
                    y1={graph.y(point.value)}
                    y2={graph.y(point.value)}
                    className="inspection-point"
                  />
                ) : null}
              </svg>
              <small>
                {fi.inspectRange(formatNumber(graph.min, 2), formatNumber(graph.max, 2) + ' ' + unit, graph.count)}
              </small>
            </div>
          </div>
        ),
      )}
      <p>{fi.inspectHint}</p>
    </div>
  );
}
