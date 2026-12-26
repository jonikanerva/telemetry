import './parking.css';
import './power.css';
import { useRef } from 'react';
import { useQuery } from '@tanstack/react-query';
import type { CalendarSeries, CalendarView, ChargeDetail, Gaps } from 'telemetry-web-api-client';
import { formatClock, formatFixed, formatSigned } from '../format/format.js';
import { Glyph } from './Glyph.js';
import { useArchive, usePinned, More } from './Archive.js';
import { DetailHeader, LostSelection, type Selection, useDetail, useOpen } from './detail.js';
import { ChargeArea, Plot, type Dot } from './Plot.js';
import { Feedback, PreviewNotice } from './Shared.js';
import { useNearby } from './TripRow.js';
import {
  calendarQuery,
  useExtras,
  useJournal,
  useRange,
  time,
  day,
  show,
  euros,
  duration,
  archiveDate,
  archiveTime,
  previewQuery,
  reach,
} from './data.js';
import {
  buildStays,
  chargeMatches,
  chargeText,
  power,
  powerDrop,
  powerPoints,
  parkingDots,
  outsideDuring,
  stayArea,
  stayDrives,
  stayName,
  readingChange,
  seriesChange,
  liveUse,
  type Stay,
} from './stays.js';

function ChargeTag({ stay, charges }: { readonly stay: Stay; readonly charges: readonly ChargeDetail[] }) {
  const first = charges[0];
  if (!stay.charges.length) return <span className="stop-idle" />;
  const one = stay.charges.length === 1;
  const drop = one && first && powerDrop(first);
  const cost =
    charges.length === stay.charges.length && charges.every((c) => c.cost.state === 'estimate' && c.cost.complete)
      ? charges.reduce((s, c) => s + (c.cost.state === 'estimate' ? c.cost.euros : 0), 0)
      : null;
  return (
    <span
      className={'stop-charged' + (drop ? ' has-power-drop' : '')}
      title={drop ? 'Keskiteho ' + show(power(first.intervals), 'kW') : undefined}
    >
      <span>
        <Glyph name="charge" size={17} />
        {one ? (first ? chargeText(first) : 'Lataus') : String(stay.charges.length) + ' latausta'}
      </span>
      {cost !== null ? (
        <small>{euros(cost)}</small>
      ) : one && first?.cost.state === 'estimate' ? (
        <small>Osasumma</small>
      ) : null}
    </span>
  );
}
function Mini({ s, dots }: { readonly s: Stay; readonly dots: readonly Dot[] }) {
  const values = dots.flatMap((p) => p.value ?? []);
  const a = Date.parse(s.start),
    span = Date.parse(s.until) - a;
  if (values.length < 2 || span <= 0 || s.cut) return <span className="stop-mini no-route">–</span>;
  const lo = Math.min(...values),
    hi = Math.max(...values);
  const x = (ms: number) => ((ms - a) / span) * 180;
  const y = (v: number) => 21 - ((v - (lo + hi) / 2) / Math.max(hi - lo, 4)) * 32;
  const point = (ms: number, v: number) => String(x(ms)) + ',' + String(y(v));
  const last = dots.at(-1);
  const paths = dots.flatMap((p, i) => {
    const prior = dots[i - 1];
    if (!prior || prior.value === null || p.value === null || p.join === false) return [];
    const charge = p.charging;
    return (
      <path
        key={p.at}
        d={'M' + point(prior.at, prior.value) + 'L' + point(p.at, p.value)}
        className={charge ? 'stop-up' : 'stop-level'}
        vectorEffect="non-scaling-stroke"
      />
    );
  });
  return (
    <span className="stop-mini">
      <svg viewBox="0 0 180 42" preserveAspectRatio="none" fill="none" aria-hidden="true">
        <ChargeArea dots={dots} x={x} y={y} height={42} />
        {paths}
      </svg>
      {last?.value != null && (
        <i
          aria-hidden="true"
          style={{ right: String(100 - x(last.at) / 1.8) + '%', top: String((100 * y(last.value)) / 42) + '%' }}
        />
      )}
    </span>
  );
}
/** A group of four stays reads the names of its adjacent drives at once. */
function StayRows({
  stays,
  from,
  charges: all,
  today,
  calendar,
  current,
}: {
  readonly stays: readonly Stay[];
  readonly from: number;
  readonly charges: readonly ChargeDetail[];
  readonly today: string;
  readonly calendar: CalendarView | undefined;
  readonly current: CalendarView | undefined;
}) {
  const first = useRef<HTMLButtonElement>(null);
  const open = useOpen();
  const block = stays.slice(from, from + 4);
  const drives = stayDrives(block);
  const previews = useQuery(previewQuery(drives, useNearby(first)));
  const buttons = block.map((s, i) => {
    const index = from + i;
    const charges = chargeMatches(s, all);
    const site = stayName(s, charges, stayArea(s, drives, previews.data));
    const length = duration(s.start, s.until);
    const readings = s.end ? calendar : current;
    const series = readings?.signals;
    const points = liveUse(s, series?.soc_percent, s.points, readings?.gaps);
    return (
      <button
        type="button"
        className={'park-row park-columns' + (s.end ? '' : ' current-stop')}
        key={s.start}
        ref={i === 0 ? first : undefined}
        data-return={'stay' + String(index)}
        onClick={() => {
          open({ type: 'stay', rows: stays, index, origin: 'Parkissa' });
        }}
      >
        <span className="stop-place">
          <span className="stop-symbol">
            <Glyph name={site === 'Koti' ? 'home' : site === 'Työpaikka' ? 'work' : 'pin'} size={22} />
          </span>
          <span>
            <b>
              {site}
              {!s.end && (
                <span className="stop-live">
                  <i />
                  Nyt
                </span>
              )}
              <span className="stop-compact-duration">{length}</span>
            </b>
            <small>{archiveTime(s.start, s.end, today)}</small>
          </span>
        </span>
        <span className="stop-length">{length}</span>
        <Mini s={s} dots={parkingDots(s, charges, series?.soc_percent, readings?.gaps)} />
        <ChargeTag stay={s} charges={charges} />
        <span className="stop-used">
          <strong>
            {show(points)}
            {points !== null && <span> %</span>}
          </strong>
          <small>Akusta kului</small>
        </span>
        <Glyph name="next" className="row-tip" />
      </button>
    );
  });
  return (
    <>
      <PreviewNotice query={previews} />
      {buttons}
    </>
  );
}
export function Parking() {
  const archive = useArchive('/parkissa');
  const pinned = usePinned(14);
  const result = useJournal(archive.end, archive.days, 'stays');
  const stays = result.data && !result.loadingMore && !result.failed ? buildStays(result.data, true) : [];
  const extra = useExtras(
    archive.end,
    archive.days,
    'charges',
    result.data,
    stays.flatMap((s) => s.charges),
  );
  const calendar = useQuery(calendarQuery({ end: archive.end, days: '30' }));
  const needsCurrent = archive.end !== archive.today && stays.some((s) => s.end === null);
  const current = useQuery({ ...calendarQuery({ end: archive.today, days: '30' }), enabled: needsCurrent });
  return (
    <section className="parking-page">
      <header className="park-head" data-pinned={pinned}>
        <h1>Parkissa</h1>
        {archive.controls}
      </header>
      {(result.pending || result.loadingMore) && <Feedback kind="loading" />}
      {result.failed && <Feedback kind="error" retry={result.retry} />}
      {(result.data?.cut || extra.data?.cut) && <Feedback kind="partial" />}
      {(extra.isError || calendar.isError || (needsCurrent && current.isError)) && (
        <Feedback kind="partial">Osa lataus- tai varaustiedoista puuttuu.</Feedback>
      )}
      {stays.length > 0 ? (
        <>
          <div className="park-headings park-columns" aria-hidden="true">
            <span>Paikka ja aika</span>
            <span>Kesto</span>
            <span>Varaustaso</span>
            <span>Lataus</span>
            <span>Akusta kului</span>
            <span />
          </div>
          <div className="park-list">
            {Array.from({ length: Math.ceil(stays.length / 4) }, (_, i) => (
              <StayRows
                key={stays[i * 4]?.start}
                stays={stays}
                from={i * 4}
                charges={extra.data?.charges ?? []}
                today={archive.today}
                calendar={calendar.data}
                current={needsCurrent ? current.data : calendar.data}
              />
            ))}
          </div>
        </>
      ) : (
        !result.pending &&
        !result.loadingMore &&
        !result.failed && <Feedback kind="empty">Ei pysäköintejä tällä jaksolla.</Feedback>
      )}
      {!archive.month && result.data?.earlier && !result.loadingMore && <More click={archive.more} stays />}
    </section>
  );
}

function Charge({ c, until }: { readonly c: ChargeDetail; readonly until: string }) {
  const e = c.event,
    dc = c.mode === 'dc',
    rows = powerPoints(c),
    drop = powerDrop(c);
  const label =
    c.place === 'home' && c.mode === 'ac' ? 'Kotilataus' : dc ? 'DC-lataus' : c.mode === 'ac' ? 'AC-lataus' : 'Lataus';
  const pct = readingChange(e.values.soc_start_percent, e.values.soc_end_percent);
  const price =
    c.cost.state === 'estimate' && c.cost.priced_kwh > 0
      ? formatFixed((c.cost.euros * 100) / c.cost.priced_kwh, 2) + ' c/kWh'
      : null;
  const avg = c.mode === 'ac' ? power(c.intervals) : null;
  const kw = dc ? c.peak : avg;
  const metrics = [
    ['Verkosta', c.grid_kwh === null ? null : show(c.grid_kwh, 'kWh', 2)],
    ['Akkuun', e.values.energy_change_kwh === null ? null : show(e.values.energy_change_kwh, 'kWh', 2)],
    ['Keskihinta', price],
    [
      'Hyötysuhde',
      c.efficiency_percent === null ? null : (c.grid_complete ? '' : '≈ ') + show(c.efficiency_percent, '%'),
    ],
  ].filter(([, value]) => value !== null);
  const markers = drop
    ? [
        { at: (drop.start + drop.at) / 2, value: drop.before, label: show(drop.before, 'kW') },
        { at: (drop.at + drop.end) / 2, value: drop.after, label: show(drop.after, 'kW') },
      ]
    : [];
  return (
    <details className="charge-breakdown">
      <summary>
        <span className="event-logo charge-logo">
          <Glyph name="charge" size={22} />
        </span>
        <span className="event-label">
          <b>{label}</b>
          <small>{archiveTime(e.start, e.end)}</small>
        </span>
        <span className="event-duration">
          {e.end ? duration(e.start, e.end) : e.state === 'end_unknown' ? 'Loppu ei tiedossa' : 'Kesken'}
        </span>
        {pct !== null && <span className="event-gain">{formatSigned(pct)} %</span>}
        {kw !== null && (
          <span className="event-kw">
            <small>{dc ? 'Huipputeho' : c.grid_complete ? 'Keskiteho' : 'Mitattu osuus'}</small>
            <b>{show(kw, 'kW')}</b>
          </span>
        )}
        {c.cost.state === 'estimate' && (
          <strong>
            {!c.cost.complete && <small>Osasumma</small>}
            {euros(c.cost.euros)}
          </strong>
        )}
        <Glyph name="down" size={18} className="deco-down" />
      </summary>
      <div className="charge-expanded">
        <figure className="charge-power">
          <figcaption>
            Latausteho
            {!dc && (
              <span className="power-guide">
                <i />
                11 kW
              </span>
            )}
          </figcaption>
          <Plot
            title="Latausteho"
            tracks={[{ title: 'Teho', color: 'var(--amber)', dots: rows }]}
            unit="kW"
            from={Date.parse(e.start)}
            to={Date.parse(e.end ?? until)}
            labels={markers}
            {...(dc ? {} : { reference: 11 })}
          />
        </figure>
        {metrics.length > 0 && (
          <div className="stop-charge-values">
            {metrics.map(([name, value]) => (
              <span key={name}>
                <small>{name}</small>
                <b>{value}</b>
              </span>
            ))}
          </div>
        )}
      </div>
      {c.cost.state === 'estimate' && c.grid_kwh !== null && c.cost.priced_kwh < c.grid_kwh - 0.00001 && (
        <p className="charge-missing">
          Hinnoiteltu {show(c.cost.priced_kwh, 'kWh', 2)} / {show(c.grid_kwh, 'kWh', 2)}
        </p>
      )}
      {c.place === 'home' && c.mode === 'ac' && c.cost.state !== 'estimate' && (
        <p className="charge-missing">Kotilatauksen hintaa ei saatu.</p>
      )}
      {Boolean(c.pauses) && <p className="charge-missing">Latauksessa oli tauko.</p>}
      {c.grid_decreased && <p className="charge-missing">Laturin energialaskurin lukema pieneni.</p>}
      {(!c.grid_complete || c.grid_decreased) && !dc && (
        <p className="charge-missing">Verkosta ladatun energian mittaus on vajaa.</p>
      )}
    </details>
  );
}
export function activities(s: Stay) {
  const list = s.items.flatMap(
    (x) =>
      [
        { at: x.hvac_at, label: 'Ilmastointi', icon: 'air' },
        { at: x.heater_at, label: 'Akun lämmitys', icon: 'warm' },
        { at: x.defrost_at, label: 'Sulatus', icon: 'defrost' },
        { at: x.sentry_at, label: 'Sentry', icon: 'watch' },
        { at: x.precondition_at, label: 'Esilämmitys', icon: 'air' },
      ] as const,
  );
  return list
    .filter((m): m is typeof m & { at: string } => m.at !== null)
    .sort((a, b) => Date.parse(a.at) - Date.parse(b.at));
}
function Climate({
  s,
  series,
  gaps,
}: {
  readonly s: Stay;
  readonly series: CalendarSeries | undefined;
  readonly gaps: Gaps | undefined;
}) {
  const events = activities(s),
    until = Date.parse(s.until),
    start = Math.max(until - 1800000, Date.parse(s.start));
  const before = events.filter((e) => Date.parse(e.at) >= start && e.icon !== 'watch');
  const delta = seriesChange(series, start, until, gaps);
  const other = events.filter((e) => !before.includes(e));
  return (
    <>
      {other.map((e) => (
        <div className="simple-event" key={e.label + e.at}>
          <span className="event-logo">
            <Glyph name={e.icon} />
          </span>
          <div className="event-label">
            <b>{e.label}</b>
            <small>
              {archiveDate(day(e.at))} {time(e.at)}
            </small>
          </div>
        </div>
      ))}
      {before.length > 0 && (
        <details className="heating-breakdown">
          <summary>
            <span className="event-logo">
              <Glyph name="air" />
            </span>
            <span className="event-label">
              <b>{s.end ? 'Ennen lähtöä' : 'Viimeisen puolen tunnin aikana'}</b>
              <small>
                {formatClock(start)} – {formatClock(until)}
              </small>
            </span>
            <span className="event-activities">
              {before.map((e) => (
                <Glyph name={e.icon} key={e.label + e.at} />
              ))}
            </span>
            <strong>
              {delta !== null && (
                <>
                  <small>Akun muutos</small>
                  {formatSigned(delta, 2)} kWh
                </>
              )}
            </strong>
            <Glyph name="down" className="deco-down" />
          </summary>
          <div className="stop-activities">
            {before.map((e) => (
              <span key={e.label + e.at} title={'Ensimmäinen havainto klo ' + time(e.at)}>
                <Glyph name={e.icon} size={18} />
                {e.label}
              </span>
            ))}
          </div>
        </details>
      )}
    </>
  );
}
function StayInfo({ s, selection }: { readonly s: Stay; readonly selection: Selection }) {
  const drives = stayDrives([s]);
  const previews = useQuery(previewQuery(drives));
  const { rate } = useRange();
  const detailDay = day(s.until);
  const calendar = useQuery(calendarQuery({ end: detailDay, days: '30' }));
  const charging = useExtras(detailDay, s.charges.length ? 30 : 0, 'charges', null, s.charges);
  const charges = chargeMatches(s, charging.data?.charges ?? []);
  const signals = calendar.data?.signals;
  const dots = parkingDots(s, charges, signals?.soc_percent, calendar.data?.gaps);
  const percent = liveUse(s, signals?.soc_percent, s.points, calendar.data?.gaps);
  const energy = liveUse(s, signals?.energy_remaining_kwh, s.kwh, calendar.data?.gaps);
  const km = reach(energy, rate);
  const temperatures = outsideDuring(s, signals?.outside_temp_c);
  const last = dots.at(-1)?.value;
  const tracks = [{ title: 'Varaustaso', color: 'var(--accent)', dots }];
  const events = activities(s);
  const markers = [events.find((e) => e.icon === 'watch'), events.find((e) => e.icon === 'air')];
  return (
    <article className="parking-page single-stop">
      <DetailHeader
        selection={selection}
        title={stayName(s, charges, stayArea(s, drives, previews.data))}
        subtitle={archiveTime(s.start, s.end, undefined, true) + ' · ' + duration(s.start, s.until)}
      />
      <PreviewNotice query={previews} />
      {(s.cut || calendar.data?.gaps.truncated || calendar.data?.journal.truncated || charging.data?.cut) && (
        <Feedback kind="partial" />
      )}
      {calendar.isError && (
        <Feedback
          kind="error"
          retry={() => {
            void calendar.refetch();
          }}
        />
      )}
      <div className="stop-overview">
        <section className="stop-history">
          <div className="stop-graph-head">
            <h2>Varaustaso</h2>
            {s.charges.length > 0 && (
              <span>
                <Glyph name="charge" size={16} /> Lataus
              </span>
            )}
          </div>
          {calendar.isPending ? (
            <Feedback kind="loading" />
          ) : (
            <Plot
              title="Varaus pysäköinnin aikana"
              tracks={tracks}
              from={Date.parse(s.start)}
              to={Date.parse(s.until)}
              unit="%"
              highlightGain
              guides={markers.flatMap((e) => (e ? [{ at: Date.parse(e.at), label: e.label, icon: e.icon }] : []))}
            />
          )}
        </section>
        <section className="stop-consumption">
          <h2>Seisontakulutus</h2>
          <div className="stop-number">
            <b>{show(percent)}</b>
            {percent !== null && ' %'}
          </div>
          <div className="stop-counter">
            <span>
              <Glyph name="battery" size={19} />
              Energia
            </span>
            <b>{show(energy, 'kWh', 2)}</b>
          </div>
          <div className="stop-counter">
            <span>
              <Glyph name="route" size={19} />
              Toimintamatka
            </span>
            <b>
              {km !== null ? '≈ ' : ''}
              {show(km, 'km', 0)}
            </b>
          </div>
          {s.charges.length > 0 && <small>Vain latausten ulkopuolinen aika</small>}
        </section>
      </div>
      <section className="stay-events">
        <h2>{s.end ? 'Pysäköinnin aikana' : 'Pysäköinti nyt'}</h2>
        <div className="event-stack">
          {s.charges.length > 0 &&
            (charging.isPending ? (
              <Feedback kind="loading" />
            ) : charging.isError ? (
              <Feedback
                kind="error"
                retry={() => {
                  void charging.refetch();
                }}
              />
            ) : charges.length !== s.charges.length ? (
              <Feedback kind="partial">Osa lataustiedoista puuttuu.</Feedback>
            ) : null)}
          {charges.map((c) => (
            <Charge key={c.event.start} c={c} until={s.until} />
          ))}
          <Climate s={s} series={signals?.energy_remaining_kwh} gaps={calendar.data?.gaps} />
          <div className="context-stop">
            {temperatures && (
              <span>
                <Glyph name="therm" size={19} /> Ulkona <b>{temperatures}</b>
              </span>
            )}
            <span>
              <Glyph name="battery" size={19} />
              {s.end ? 'Varaus lähtiessä' : 'Viimeisin varaus'} <b>{show(last, '%')}</b>
            </span>
          </div>
        </div>
      </section>
    </article>
  );
}
export function StayDetail() {
  const selection = useDetail();
  const s = selection?.type === 'stay' ? selection.rows[selection.index] : undefined;
  if (selection?.type !== 'stay' || !s) return <LostSelection drive={false} />;
  return <StayInfo key={s.start} s={s} selection={selection} />;
}
