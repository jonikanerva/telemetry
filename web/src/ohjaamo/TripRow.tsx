import './rows.css';
import { useEffect, useRef, useState, type CSSProperties, type RefObject } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { ActivityItem, RouteShape, TadDrive } from 'telemetry-web-api-client';
import { tadShare } from '../tad/view-state.js';
import { fi } from '../i18n/fi.js';
import { Glyph } from './Glyph.js';
import {
  archiveDate,
  completed,
  day,
  driveWh,
  duration,
  previewQuery,
  show,
  tadFor,
  time,
  tripHeading,
  tripName,
} from './data.js';
import { useOpen } from './detail.js';
import { PreviewNotice } from './Shared.js';

export function pctStyle(percent: number): CSSProperties & { '--pct': string } {
  return { '--pct': String(Math.min(Math.max(0, percent), 100)) + '%' };
}
function Mini({ shape }: { readonly shape: RouteShape | undefined }) {
  const lines = shape?.segments ?? [];
  const start = lines[0]?.[0],
    end = lines.at(-1)?.at(-1);
  if (!start || !end)
    return (
      <span className="trace no-route" aria-label="Ei reittikuvaa">
        <Glyph name="route" />
      </span>
    );
  const x = (v: number) => 12 + 162 * v,
    y = (v: number) => 8 + 60 * v;
  return (
    <svg className="trace" role="img" aria-label="Ajoreitin muoto" viewBox="0 0 186 76" fill="none">
      {lines.map((segment) => {
        const points = segment.map((p) => String(x(p.x)) + ',' + String(y(p.y))).join(' ');
        return (
          <polyline
            key={points}
            points={points}
            stroke="currentColor"
            strokeWidth="3.3"
            strokeLinejoin="round"
            strokeLinecap="round"
          />
        );
      })}
      <circle cx={x(start.x)} cy={y(start.y)} r="5" stroke="currentColor" strokeWidth="3" fill="var(--trace-surface)" />
      <rect x={x(end.x) - 5} y={y(end.y) - 5} width="10" height="10" rx="1.5" fill="currentColor" />
    </svg>
  );
}

type ListProps = {
  readonly rows: readonly ActivityItem[];
  readonly tad: readonly TadDrive[];
  readonly mode: 'auto' | 'history' | 'tad';
  readonly today: string;
  readonly neighbors?: readonly ActivityItem[];
};
export function TripRows(props: ListProps) {
  const { rows } = props;
  const batches = [];
  const first = rows[0];
  const offset = props.neighbors && first ? Math.max(0, props.neighbors.indexOf(first)) : 0;
  for (let i = 0; i < rows.length;) {
    const block = rows.slice(i, i + 8 - ((offset + i) % 8));
    i += block.length;
    batches.push(<Batch key={block[0]?.event.start} {...props} block={block} />);
  }
  return batches;
}
/** Reads start shortly before the first row of a group scrolls into view. */
export function useNearby(first: RefObject<HTMLElement | null>, always = false) {
  const [visible, setVisible] = useState(always);
  useEffect(() => {
    const target = first.current;
    if (always || !target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        setVisible(entries.some((e) => e.isIntersecting));
      },
      { rootMargin: '660px 0px' },
    );
    observer.observe(target);
    return () => {
      observer.disconnect();
    };
  }, [first, always]);
  return visible;
}
function Batch({
  rows,
  block,
  tad,
  mode,
  today,
  neighbors = rows,
}: ListProps & { readonly block: readonly ActivityItem[] }) {
  const first = useRef<HTMLButtonElement>(null);
  const visible = useNearby(first, mode === 'auto');
  const start = block[0] ? Math.max(0, neighbors.indexOf(block[0])) : 0;
  const base = start - (start % 8);
  const drives = neighbors.slice(base, base + 8).flatMap(completed);
  const shapes = useQuery(previewQuery(drives, visible));
  const open = useOpen();
  const home = mode === 'auto',
    assist = mode === 'tad';
  const buttons = block.map((item, i) => {
    const e = item.event,
      v = e.values;
    const evidence = tadFor(tad, item);
    const known = evidence?.kind === 'observed' ? evidence : null;
    const observed = tadShare(evidence) ?? '–';
    const shape = shapes.data?.shapes[start - base + i];
    const { title, detail } = assist
      ? { title: tripName(item, shape), detail: archiveDate(day(e.start), today) + ' · ' + time(e.start) }
      : tripHeading(item, home ? today : undefined, shape);
    const label = [detail, e.data_loss && 'Katkos'].filter(Boolean).join(' · ');
    const a = v.soc_start_percent?.value,
      b = v.soc_end_percent?.value;
    return (
      <button
        type="button"
        key={e.start}
        data-return={'drive' + String(neighbors.indexOf(item))}
        ref={i === 0 ? first : undefined}
        className={home ? 'trip row-trip' : 'journey-row ' + (assist ? 'tad-mode' : 'history')}
        onClick={() => {
          open({
            type: 'drive',
            rows: neighbors,
            index: neighbors.indexOf(item),
            tad,
            origin: home ? 'Auto' : assist ? 'TAD' : 'Ajot',
          });
        }}
      >
        <Mini shape={shape} />
        <span className={home ? 'r-when' : 'trip-place'}>
          <b>{title}</b>
          {label && <small>{label}</small>}
        </span>
        <span className={home ? 'r-km' : 'trip-distance'}>
          <b>{show(v.distance_km, 'km')}</b>
          <small>{e.end ? duration(e.start, e.end) : '–'}</small>
        </span>
        {assist ? (
          <span className="assisted-distance">
            <small>TAD-matka</small>
            {show(known?.assisted_km, 'km')}
          </span>
        ) : (
          <span className={home ? 'r-battery' : 'trip-change'}>
            <Glyph name="batteryFull" />
            <span className="change">
              {a === undefined || b === undefined ? (
                '–'
              ) : (
                <>
                  {show(a, '', 0)} <Glyph name="arrow" size={15} /> {show(b, '%', 0)}
                </>
              )}
            </span>
          </span>
        )}
        {!home && !assist && <span className="trip-eff">{show(driveWh(item), 'Wh/km', 0)}</span>}
        <span className={home ? 'r-tad' : 'trip-share'}>
          <span
            className={home ? 'tad' : undefined}
            title={evidence && evidence.kind !== 'observed' ? fi.tad.reasons[evidence.kind] : undefined}
          >
            {home && <Glyph name="wheel" size={17} />}
            TAD {observed}
          </span>
          {known?.partial ? (
            <small title={fi.tad.partial}>osasta ajoa</small>
          ) : (
            known && <i style={pctStyle(known.share_percent)} />
          )}
        </span>
        <Glyph name="next" size={20} className={home ? 'row-next' : 'row-tip'} />
      </button>
    );
  });
  return (
    <>
      <PreviewNotice query={shapes} />
      {buttons}
    </>
  );
}
