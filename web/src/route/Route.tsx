import './route.css';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';
import type { DriveRoute, DriveView } from 'telemetry-web-api-client';
import { fi } from '../i18n/fi.js';
import { formatClock } from '../format/format.js';
import { Glyph } from '../ohjaamo/Glyph.js';
import { toViewState } from '../view-state.js';
import { badge, badgeWidth, closest, endpoints, fit, lines, marker, stretch, track } from './geometry.js';
import type { Endpoint, XY } from './geometry.js';
import type { MapControls } from './basemap.js';
import type { Manual } from '../tad/view-state.js';

type Cursor = { readonly time: number; readonly select: (time: number) => void };
type Names = { readonly origin: string | null; readonly destination: string | null };
type Stretches = { readonly manual: readonly Manual[] };
type Props = Cursor & Names & Stretches & { readonly view: DriveView };

export function Route({ view, manual, time, select, origin, destination }: Props) {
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
  return (
    <Drawing
      origin={origin}
      destination={destination}
      key={start + end}
      route={result.data}
      manual={manual}
      time={time}
      select={select}
    />
  );
}

function Drawing({
  route,
  manual,
  time,
  select,
  origin,
  destination,
}: Cursor & Names & Stretches & { readonly route: DriveRoute }) {
  const fixes = useMemo(() => track(route), [route]);
  const first = fixes[0],
    last = fixes.at(-1);
  const container = useRef<HTMLDivElement>(null);
  const surface = useRef<HTMLDivElement>(null);
  const controls = useRef<MapControls | null>(null);
  const [size, resize] = useState({ width: 0, height: 0 });
  const [mode, change] = useState<'loading' | 'ready' | 'failed'>('loading');
  const [expanded, expand] = useState(false);
  useEffect(() => {
    if (!expanded) return;
    const close = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        expand(false);
      }
    };
    document.addEventListener('keydown', close);
    return () => {
      document.removeEventListener('keydown', close);
    };
  }, [expanded]);
  const [projected, setProjected] = useState<XY[]>([]);
  const online = mode === 'loading' || mode === 'ready';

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

  useEffect(() => {
    const target = container.current;
    if (!target || !online) return;
    let live = true;
    const failed = () => {
      if (live) change('failed');
    };
    const timer = setTimeout(failed, 15000);
    void import('./basemap.js')
      .then(({ attach }) => {
        if (!live) return;
        controls.current = attach(target, fixes, {
          selected: select,
          projected: (points) => {
            if (live) setProjected(points);
          },
          failed,
          loaded: () => {
            clearTimeout(timer);
            if (live) change('ready');
          },
        });
      })
      .catch(failed);
    return () => {
      live = false;
      clearTimeout(timer);
      controls.current?.dispose();
      controls.current = null;
    };
  }, [online, fixes, select]);

  const { width, height } = size;
  const points = useMemo(
    () => (online && projected.length === fixes.length ? projected : fit(fixes, width, height)),
    [online, projected, fixes, width, height],
  );
  const paths = useMemo(() => lines(fixes, points), [fixes, points]);
  const full = useMemo(() => paths.join(' '), [paths]);
  const latest = fixes.findLastIndex((p) => p.ms <= time);
  const past = useMemo(() => paths.slice(0, latest + 1).join(' '), [paths, latest]);
  const own = useMemo(() => manual.map((m) => stretch(fixes, points, m)).join(' '), [manual, fixes, points]);
  const sample = marker(route, time);
  const pin = sample === null ? undefined : points[fixes.findIndex((p) => p.at === sample.at)];
  const names = [origin ?? fi.routeStart, destination ?? fi.routeEnd] as const;
  const labelWidth = badgeWidth(names);
  const { start, end } = endpoints(points, width, height, labelWidth);
  const markerLabel = ({ point, label: { x, y } }: Endpoint, label: string, begin: boolean) => {
    return (
      <g className={begin ? 'route-first' : 'route-last'}>
        <circle cx={point.x} cy={point.y} r="6" />
        <rect x={x - labelWidth / 2} y={y - badge.height / 2} rx="6" width={labelWidth} height={badge.height} />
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
    <section
      className={expanded ? 'route map-frame enlarged route-expanded' : 'route map-frame'}
      aria-label={fi.routeTitle}
    >
      <div className="visually-hidden">
        {fi.routeCount(fixes.length)} ·{' '}
        {pin && sample ? fi.routeFix(formatClock(Date.parse(sample.at))) : fi.routeMissing}
      </div>
      <div className="route-surface" ref={surface}>
        {online ? <div className="route-map" ref={container} /> : null}
        <svg
          className="route-plane"
          viewBox={width === 0 ? undefined : `0 0 ${String(width)} ${String(height)}`}
          role="img"
          aria-label={fi.routeDescription(formatClock(first.ms), formatClock(last.ms))}
          onClick={(e) => {
            const rect = e.currentTarget.getBoundingClientRect();
            const fix = fixes[closest(points, { x: e.clientX - rect.left, y: e.clientY - rect.top })];
            if (fix) select(fix.ms);
          }}
        >
          <path className="route-outline" d={full} />
          <path className="route-full" d={full} />
          <path className="route-past" d={past} />
          {own && <path className="route-manual" d={own} />}
          {manual
            .filter((m) => m.stage === 'takeover')
            .map((m) => {
              // A slow car sends few positions. The last one is still its place.
              const point = points[fixes.findLastIndex((p) => p.ms <= Date.parse(m.from))];
              return (
                point && (
                  <circle key={m.from} className="route-takeover" cx={point.x} cy={point.y} r="7">
                    <title>{fi.tad.stages.takeover + ' ' + formatClock(Date.parse(m.from))}</title>
                  </circle>
                )
              );
            })}
          {start ? markerLabel(start, names[0], true) : null}
          {end ? markerLabel(end, names[1], false) : null}
          {pin ? (
            <g className="route-marker">
              <circle cx={pin.x} cy={pin.y} r="16" />
              <circle cx={pin.x} cy={pin.y} r="8" />
            </g>
          ) : null}
        </svg>
      </div>
      {online ? (
        <div className="route-map-footer">
          <div className="route-zoom">
            <button
              type="button"
              aria-label={fi.routeZoomIn}
              onClick={() => {
                controls.current?.zoom(1);
              }}
            >
              +
            </button>
            <button
              type="button"
              aria-label={fi.routeZoomOut}
              onClick={() => {
                controls.current?.zoom(-1);
              }}
            >
              −
            </button>
            <button
              type="button"
              onClick={() => {
                controls.current?.zoom(0);
              }}
            >
              {fi.routeFit}
            </button>
          </div>
          <div className="route-attribution">
            <a rel="noreferrer" target="_blank" href="https://openfreemap.org/">
              OpenFreeMap
            </a>{' '}
            <a rel="noreferrer" target="_blank" href="https://openmaptiles.org/">
              © OpenMapTiles
            </a>{' '}
            <a rel="noreferrer" target="_blank" href="https://www.openstreetmap.org/copyright">
              © OpenStreetMap
            </a>
          </div>
        </div>
      ) : null}
      <button
        type="button"
        className="map-size"
        aria-label={expanded ? 'Pienennä kartta' : 'Suurenna kartta'}
        aria-pressed={expanded}
        onClick={() => {
          expand(!expanded);
        }}
      >
        <Glyph name={expanded ? 'shrink' : 'expand'} />
      </button>
      {mode === 'failed' && (
        <div role="status" className="route-notice">
          {fi.routeFailure}{' '}
          <button
            type="button"
            onClick={() => {
              setProjected([]);
              change('loading');
            }}
          >
            {fi.retry}
          </button>
        </div>
      )}
      {mode === 'loading' && (
        <div role="status" className="route-notice">
          {fi.routeMapLoading}
        </div>
      )}
      {route.truncated && <p className="route-notice">{fi.routeTruncated}</p>}
      {fixes.length === 2 && <p className="route-notice">{last.join ? fi.routePair : fi.routePairGap}</p>}
    </section>
  );
}
