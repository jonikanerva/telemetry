import './route.css';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';
import type { DriveRoute, DriveView } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';
import { preciseClock } from '../overview/view-state.js';
import { toViewState } from '../view-state.js';
import { closest, fit, lines, marker, track } from './geometry.js';
import type { XY } from './geometry.js';

type Cursor = { readonly time: number; readonly select: (time: number) => void };
type Props = Cursor & { readonly view: DriveView };

export function Route({ view, time, select }: Props) {
  const { start, end } = view;
  const query = useQuery({
    queryKey: ['drive-route', start, end],
    queryFn: async ({ signal }) => unwrap(await api.getDriveRoute({ start, end }, { signal })),
    gcTime: 0,
  });
  const result = toViewState(query);
  if (result.kind === 'loading') return <p role="status">{fi.routeLoading}</p>;
  if (result.kind === 'unavailable')
    return (
      <p role="alert">
        {fi.routeError}{' '}
        <button
          type="button"
          onClick={() => {
            void query.refetch();
          }}
        >
          {fi.routeLoadRetry}
        </button>
      </p>
    );
  return <Drawing key={start + end} route={result.data} time={time} select={select} />;
}

function Drawing({ route, time, select }: Cursor & { readonly route: DriveRoute }) {
  const fixes = useMemo(() => track(route), [route]);
  const first = fixes[0],
    last = fixes.at(-1);
  const surface = useRef<HTMLDivElement>(null);
  const [size, resize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const node = surface.current;
    if (!node) return;
    const update = () => {
      resize({ width: node.clientWidth, height: node.clientHeight });
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(node);
    return () => {
      observer.disconnect();
    };
  }, [fixes]);

  const { width, height } = size;
  const points = useMemo(() => fit(fixes, width, height), [fixes, width, height]);
  const paths = useMemo(() => lines(fixes, points), [fixes, points]);
  const full = useMemo(() => paths.join(' '), [paths]);
  const latest = fixes.findLastIndex((p) => p.ms <= time);
  const past = useMemo(() => paths.slice(0, latest + 1).join(' '), [paths, latest]);
  const sample = marker(route, time);
  const pin = sample === null ? undefined : points[fixes.findIndex((p) => p.at === sample.at)];
  const start = points[0],
    end = points.at(-1);
  const markerLabel = (point: XY, label: string, begin: boolean) => {
    const x = Math.min(width - 30, Math.max(30, point.x));
    const y = point.y + (begin ? -22 : 22);
    return (
      <g className={begin ? 'route-first' : 'route-last'}>
        <circle cx={point.x} cy={point.y} r="6" />
        <rect x={x - 26} y={y - 10} rx="6" width="52" height="20" />
        <text x={x} y={y + 4} textAnchor="middle">
          {label}
        </text>
      </g>
    );
  };
  if (fixes.length < 2 || !first || !last || route.gaps.truncated) {
    return <p className="route-sparse">{route.gaps.truncated ? fi.routeLoss : fi.routeSparse(fixes.length)}</p>;
  }
  return (
    <section className="route" aria-label={fi.routeTitle}>
      <div className="route-heading">
        <h4>{fi.routeTitle}</h4>
        <small>{fi.routeCount(fixes.length)}</small>
        <span className="route-position">
          {pin && sample ? fi.routeFix(preciseClock.format(Date.parse(sample.at))) : fi.routeMissing}
        </span>
      </div>
      <div className="route-surface" ref={surface}>
        <svg
          className="route-plane"
          viewBox={width === 0 ? undefined : `0 0 ${String(width)} ${String(height)}`}
          role="img"
          aria-label={fi.routeDescription(preciseClock.format(first.ms), preciseClock.format(last.ms))}
          onClick={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const fix = fixes[closest(points, { x: e.clientX - rect.left, y: e.clientY - rect.top })];
            if (fix) select(fix.ms);
          }}
        >
          <path className="route-outline" d={full} />
          <path className="route-full" d={full} />
          <path className="route-past" d={past} />
          {start ? markerLabel(start, fi.routeStart, true) : null}
          {end ? markerLabel(end, fi.routeEnd, false) : null}
          {pin ? (
            <g className="route-marker">
              <circle cx={pin.x} cy={pin.y} r="16" />
              <circle cx={pin.x} cy={pin.y} r="8" />
            </g>
          ) : null}
        </svg>
      </div>
      <div className="route-actions">
        <div>
          <span>{fi.routeTravelled}</span>
          <span>{fi.routeAhead}</span>
        </div>
      </div>
      {route.truncated ? <p className="day-loss">{fi.routeTruncated}</p> : null}
      {fixes.length === 2 ? <p className="route-sparse">{last.join ? fi.routePair : fi.routePairGap}</p> : null}
      <p>{fi.routeHelp}</p>
    </section>
  );
}
