import './drives.css';
import { useQuery } from '@tanstack/react-query';
import { useState } from 'react';
import {
  api,
  unwrap,
  type ActivityItem,
  type DriveView,
  type DrivePair,
  type TadDrive,
} from 'telemetry-web-api-client';
import { Route } from '../route/Route.js';
import { manualReading, tadShare, type Manual } from '../tad/view-state.js';
import { fi } from '../i18n/fi.js';
import { formatClock, formatDuration, formatSigned } from '../format/format.js';
import { channels, crosses, reading, type Field } from '../inspection/trace.js';
import { Glyph } from './Glyph.js';
import { DetailHeader, LostSelection, useDetail } from './detail.js';
import {
  archiveTime,
  periodTime,
  show,
  tadFor,
  tripName,
  tripEnds,
  day,
  tadQuery,
  completed,
  previewQuery,
} from './data.js';
import type { Areas } from './data.js';
import { Plot, type Track, type Dot } from './Plot.js';
import { pctStyle } from './TripRow.js';
import { Feedback, PreviewNotice } from './Shared.js';

type TadEvidence = TadDrive['evidence'];
const views = ['Nopeus', 'Varaustaso', 'Energia', 'Lämpötilat', 'Ennen lähtöä'] as const;
type Mode = (typeof views)[number];
function span(pair: DrivePair, unit: string) {
  return pair.start && pair.end ? show(pair.start.value) + ' → ' + show(pair.end.value, unit) : '–';
}
function Before({ view }: { readonly view: DriveView }) {
  const events = (
    [
      { name: 'Ilmastointi', icon: 'air', observed: view.hvac_at },
      { name: 'Sulatus', icon: 'defrost', observed: view.defrost_at },
      { name: 'Akun lämmitys', icon: 'warm', observed: view.heater_at },
      { name: 'Lataus', icon: 'charge', observed: view.charging_observed },
    ] as const
  ).filter((e) => e.observed);
  return (
    <div className="before-body">
      <div className="before-values">
        <div>
          <span>Mittausväli</span>
          <h3>{periodTime(view.from, view.start)}</h3>
        </div>
        <div className="value">
          <span>Matkustamo</span>
          <b>{span(view.before_cabin_c, '°C')}</b>
        </div>
        <div className="value">
          <span>Akun muutos</span>
          <b>
            {view.before_energy_change_kwh === null ? '–' : formatSigned(view.before_energy_change_kwh, 2) + ' kWh'}
          </b>
        </div>
      </div>
      {events.length > 0 && (
        <div className="before-events" role="group" aria-label="Havaitut toiminnot">
          {events.map((e) => (
            <span key={e.name}>
              <Glyph name={e.icon} size={19} />
              {e.name}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

export function slices(view: DriveView) {
  const rows = view.during.energy_kwh;
  const dots: Dot[] = [];
  for (let i = 1; i < rows.length; i++) {
    const first = rows[i - 1],
      last = rows[i];
    if (first?.value == null || last?.value == null) continue;
    const from = Date.parse(first.at),
      to = Date.parse(last.at);
    if (to <= from || to - from > channels.energy_kwh.join * 1000 || crosses(view.gaps, from, to)) continue;
    dots.push({ at: from, end: to, value: first.value - last.value });
  }
  return dots;
}
function Graph({
  view,
  manual,
  mode,
  ms,
  select,
}: {
  readonly view: DriveView;
  readonly manual: readonly Manual[];
  readonly mode: Mode;
  readonly ms: number;
  readonly select: (t: number) => void;
}) {
  if (mode === 'Ennen lähtöä') return <Before view={view} />;
  const track = (field: Field, title: string, color = 'var(--accent)'): Track => {
    const points = view.during[field];
    if (mode === 'Lämpötilat' || mode === 'Nopeus') {
      // These are visual joins. Only real samples can drive the map,
      // keyboard steps, hover readout, and statistics.
      const dots = points.flatMap((p) => (p.value === null ? [] : [{ at: Date.parse(p.at), value: p.value }]));
      if (mode === 'Nopeus') return { title, color, dots };
      return { title, color, dots, extend: true, read: (at) => reading(points, at, field, view.gaps) };
    }
    const dots = points.map((p, i) => {
      const at = Date.parse(p.at),
        prior = points[i - 1];
      const start = prior ? Date.parse(prior.at) : at;
      return { at, value: p.value, join: at - start <= channels[field].join * 1000 && !crosses(view.gaps, start, at) };
    });
    return { title, color, dots };
  };
  const tracks =
    mode === 'Nopeus'
      ? [track('speed_kmh', mode)]
      : mode === 'Varaustaso'
        ? [track('soc_percent', mode)]
        : mode === 'Energia'
          ? [{ dots: slices(view), title: mode, color: 'var(--accent)' }]
          : [
              track('inside_c', 'Sisällä'),
              track('outside_c', 'Ulkona', '#8abfff'),
              track('module_min_c', 'Akku, alin', '#ffc16d'),
              track('module_max_c', 'Akku, ylin', '#ff9287'),
            ];
  const unit = mode === 'Nopeus' ? 'km/h' : mode === 'Energia' ? 'kWh' : mode === 'Varaustaso' ? '%' : '°C';
  return (
    <>
      <div className="chart-caption">
        {mode === 'Nopeus' ? (
          <>
            <span>
              Keskinopeus <b>{show(view.mean_speed_kmh, unit, 0)}</b>
            </span>
            <span>
              Huippu <b>{show(view.peak_speed_kmh, unit, 0)}</b>
            </span>
          </>
        ) : mode === 'Varaustaso' ? (
          <span>
            Varaus <b>{span(view.soc_percent, unit)}</b>
          </span>
        ) : mode === 'Energia' ? (
          <span>
            Akusta <b>{show(view.energy_used_kwh, unit, 2)}</b>
          </span>
        ) : (
          tracks.map((s) => (
            <span key={s.title}>
              <i style={{ background: s.color }} />
              {s.title}
            </span>
          ))
        )}
      </div>
      <Plot
        key={mode}
        title={mode}
        unit={unit}
        from={Date.parse(view.start)}
        to={Date.parse(view.end)}
        tracks={tracks}
        cursor={ms}
        select={select}
        bars={mode === 'Energia'}
        bands={mode === 'Nopeus' ? manual.map((m) => ({ from: Date.parse(m.from), to: Date.parse(m.to) })) : []}
        guides={
          mode === 'Nopeus'
            ? manual
                .filter((m) => m.stage === 'takeover')
                .map((m) => ({ at: Date.parse(m.from), label: fi.tad.stages.takeover, icon: 'wheel' }))
            : []
        }
      />
    </>
  );
}
function ManualList({ manual, select }: { readonly manual: readonly Manual[]; readonly select: (t: number) => void }) {
  return (
    <ul className="drive-manual" aria-label={fi.tad.manual} title={fi.tad.manualHelp}>
      {manual.map((m) => {
        const { label, distance, pedals } = manualReading(m);
        const at = Date.parse(m.from);
        return (
          <li key={m.from}>
            <button
              type="button"
              className={m.stage}
              onClick={() => {
                select(at);
              }}
            >
              <span>
                {label} {formatClock(at)}
              </span>
              <b>{distance}</b>
              <small>{pedals}</small>
            </button>
          </li>
        );
      })}
    </ul>
  );
}
function Summary({
  item,
  view,
  tad,
  select,
}: {
  readonly item: ActivityItem;
  readonly view: DriveView;
  readonly tad: TadEvidence | undefined;
  readonly select: (t: number) => void;
}) {
  const ev = tad?.kind === 'observed' ? tad : null;
  return (
    <section aria-label="Ajon yhteenveto" className="drive-summary">
      <div className="drive-large">
        <strong>
          {show(view.distance_km)}
          {view.distance_km !== null && <span> km</span>}
        </strong>
        <b>{formatDuration(view.duration_seconds * 1000)}</b>
      </div>
      <div className="drive-kpis">
        <div>
          <span>
            <Glyph name="batteryFull" />
            Varaus
          </span>
          <b>{span(view.soc_percent, '%')}</b>
        </div>
        <div>
          <span>
            <Glyph name="charge" />
            Akusta
          </span>
          <b>{show(view.energy_used_kwh, 'kWh', 2)}</b>
        </div>
        <div>
          <span>
            <Glyph name="energy" />
            Kulutus
          </span>
          <b>{show(view.wh_per_km, 'Wh/km', 0)}</b>
        </div>
      </div>
      <div className="drive-tad">
        <div>
          <span title={ev?.partial ? fi.tad.partial : undefined}>
            <Glyph name="wheel" />
            TAD{ev?.partial ? ' · osasta ajoa' : ''}
          </span>
          <b title={tad && tad.kind !== 'observed' ? fi.tad.reasons[tad.kind] : undefined}>{tadShare(tad) ?? '–'}</b>
        </div>
        {ev && (
          <div>
            <i style={pctStyle(ev.share_percent)} />
            <small>{show(ev.assisted_km, 'km')}</small>
          </div>
        )}
      </div>
      {ev && ev.manual.length > 0 && <ManualList manual={ev.manual} select={select} />}
      {item.event.data_loss && <small>Mittauskatko</small>}
    </section>
  );
}
function Inspection({
  item,
  areas,
  tad,
  view,
}: {
  readonly item: ActivityItem;
  readonly areas: Areas | undefined;
  readonly tad: TadEvidence | undefined;
  readonly view: DriveView;
}) {
  const [mode, choose] = useState<Mode>('Nopeus');
  const [ms, select] = useState(Date.parse(view.end));
  const manual = tad?.kind === 'observed' ? tad.manual : [];
  return (
    <>
      {(view.truncated || view.gaps.truncated || view.gaps.items.length > 0) && (
        <Feedback kind="partial">Osa mittauksista puuttuu.</Feedback>
      )}
      {view.includes_pre_departure && <p className="early-notice">Energia-arvioon sisältyy aikaa ennen lähtöä.</p>}
      <div className="drive-feature">
        <Route view={view} manual={manual} time={ms} select={select} {...tripEnds(item, areas)} />
        <Summary item={item} tad={tad} view={view} select={select} />
      </div>
      <section className="plots" aria-label="Ajon mittaukset">
        <div className="plot-nav" role="group" aria-label="Mittaus">
          {views.map((name) => (
            <button
              type="button"
              key={name}
              aria-pressed={name === mode}
              onClick={() => {
                choose(name);
              }}
            >
              {name}
            </button>
          ))}
        </div>
        <Graph view={view} manual={manual} mode={mode} ms={ms} select={select} />
      </section>
    </>
  );
}
function DriveRead({
  item,
  areas,
  tad,
}: {
  readonly item: ActivityItem;
  readonly areas: Areas | undefined;
  readonly tad: TadEvidence | undefined;
}) {
  const { start, end } = item.event;
  const extra = useQuery({ ...tadQuery({ end: day(start), days: '1' }), enabled: !tad });
  const result = useQuery({
    queryKey: ['drive', start, end],
    gcTime: 0,
    enabled: end !== null,
    queryFn: async ({ signal }) => unwrap(await api.getDrive({ start, end: end ?? start }, { signal })),
  });
  if (result.isError || end === null)
    return (
      <Feedback
        kind="error"
        retry={() => {
          void result.refetch();
        }}
      />
    );
  if (result.isPending) return <Feedback kind="loading" />;
  return (
    <Inspection item={item} areas={areas} tad={tad ?? tadFor(extra.data?.drives ?? [], item)} view={result.data} />
  );
}
export function DriveDetail() {
  const selection = useDetail();
  const item = selection?.type === 'drive' ? selection.rows[selection.index] : undefined;
  const previews = useQuery(previewQuery(item ? completed(item) : []));
  const areas = previews.data?.shapes[0];
  if (selection?.type !== 'drive') return <LostSelection drive />;
  if (!item) return <LostSelection drive />;
  return (
    <article className="drive-view">
      <DetailHeader
        selection={selection}
        title={tripName(item, areas)}
        subtitle={archiveTime(item.event.start, item.event.end, undefined, true)}
      />
      <PreviewNotice query={previews} />
      <DriveRead key={item.event.start} item={item} areas={areas} tad={tadFor(selection.tad, item)} />
    </article>
  );
}
