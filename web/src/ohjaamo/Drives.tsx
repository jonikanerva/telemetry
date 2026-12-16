import { Link } from '@tanstack/react-router';
import { useState, type ReactNode } from 'react';
import type { ActivityItem } from 'telemetry-web-api-client';
import { formatDuration, formatNumber } from '../format/format.js';
import { dashboard as t } from './labels.js';
import { TripRows, pctStyle } from './TripRow.js';
import { More, useArchive, usePinned } from './Archive.js';
import { Feedback } from './Shared.js';
import { Glyph } from './Glyph.js';
import {
  useJournal,
  useToday,
  useExtras,
  day,
  isShort,
  isDrive,
  hasPreheat,
  energyUsed,
  tripName,
  clockDate,
  calendarLabel,
  show,
} from './data.js';

const tabs = [
  ['/ajot', t.history],
  ['/ajot/tad', t.tad],
  ['/ajot/tilastot', t.stats],
] as const;
function Drives({
  summary,
  tools,
  children,
}: {
  readonly summary?: ReactNode;
  readonly tools: ReactNode;
  readonly children: ReactNode;
}) {
  const pinned = usePinned(35);
  return (
    <section className="rides-page">
      <header className="ride-page-top" data-pinned={pinned}>
        <div className="ride-heading">
          <h1>{t.drives}</h1>
          {summary}
        </div>
        <div className="ride-nav">
          <nav aria-label={t.drives} className="subnav">
            {tabs.map(([to, label]) => (
              <Link key={to} to={to} activeOptions={{ exact: true, includeSearch: false }}>
                {label}
              </Link>
            ))}
          </nav>
          {tools}
        </div>
      </header>
      {children}
    </section>
  );
}

function sum(rows: readonly ActivityItem[]) {
  const known = rows.filter((x) => x.event.values.distance_km !== null);
  return {
    distance: known.length ? known.reduce((n, x) => n + (x.event.values.distance_km ?? 0), 0) : null,
    ms: rows.reduce((n, x) => n + Date.parse(x.event.end ?? x.event.start) - Date.parse(x.event.start), 0),
  };
}
function LoadState({ result }: { readonly result: ReturnType<typeof useJournal> }) {
  return result.failed ? (
    <Feedback kind="error" retry={result.retry} />
  ) : result.pending || result.loadingMore ? (
    <Feedback kind="loading" />
  ) : result.data?.cut ? (
    <Feedback kind="partial">{t.gap}</Feedback>
  ) : null;
}
export function History() {
  const archive = useArchive('/ajot');
  const result = useJournal(archive.end, archive.days);
  const extra = useExtras(archive.end, archive.days, 'tad', result.data);
  const rows =
    result.data?.items.filter(
      (x) =>
        isDrive(x) &&
        day(x.event.start) >= archive.from &&
        day(x.event.start) <= archive.end &&
        (archive.short || !isShort(x)),
    ) ?? [];
  const groups = Map.groupBy(rows, (row) => day(row.event.start));
  const { distance, ms } = sum(rows);
  const summary = rows.length ? (
    <span className="interval-summary">
      <span>
        {rows.length}
        {rows.length === 1 ? ' ajo' : ' ajoa'}
      </span>
      <i />
      <span>{show(distance, 'km', 0)}</span>
      <i />
      <span>{formatDuration(ms)}</span>
    </span>
  ) : null;
  const tools = (
    <div className="ride-tools">
      <label className="show-short">
        <input
          checked={archive.short}
          onChange={(e) => {
            archive.toggle(e.currentTarget.checked);
          }}
          type="checkbox"
          aria-label="Näytä myös alle kilometrin ajot"
        />
        <span>Näytä alle 1 km</span>
      </label>
      {archive.controls}
    </div>
  );
  return (
    <Drives summary={summary} tools={tools}>
      <LoadState result={result} />
      {extra.isError && <Feedback kind="partial">TAD-tietoja ei saatu.</Feedback>}
      <div className="ride-groups">
        {Array.from(groups, ([key, items]) => {
          const total = sum(items);
          return (
            <section key={key}>
              <div className="day-caption">
                <h2>
                  {clockDate(key, archive.today)}
                  {clockDate(key, archive.today) !== calendarLabel(key) && <span> {calendarLabel(key)}</span>}
                </h2>
                <span>
                  {show(total.distance, 'km')}
                  <i />
                  {formatDuration(total.ms)}
                </span>
              </div>
              <div className="ride-card">
                <TripRows
                  mode="history"
                  rows={items}
                  neighbors={rows}
                  tad={extra.data?.tad ?? []}
                  today={archive.today}
                />
              </div>
            </section>
          );
        })}
        {!result.failed && !result.pending && !result.loadingMore && !rows.length && (
          <Feedback kind="empty">Ei ajoja tällä jaksolla.</Feedback>
        )}
        {!archive.month && result.data?.earlier && !result.loadingMore && <More click={archive.more} />}
      </div>
    </Drives>
  );
}
export function Assisted() {
  const today = useToday(),
    summary = useExtras(today, 30, 'tad'),
    result = useJournal(today, 30);
  const latest = summary.data?.latest;
  const rows = result.data?.items.filter((x) => isDrive(x) && !isShort(x)).slice(0, 7) ?? [];
  return (
    <Drives tools={<span className="stat-period">Viime nollauksesta</span>}>
      <LoadState result={result} />
      {summary.isError ? (
        <Feedback
          kind="error"
          retry={() => {
            void summary.refetch();
          }}
        />
      ) : summary.isPending ? (
        <Feedback kind="loading" />
      ) : latest ? (
        <div className="tad-summary">
          <div>
            <h2>Avustetun ajon osuus</h2>
            <strong>
              {show(latest.share_percent, '', 0)} <small>%</small>
            </strong>
          </div>
          <div className="tad-meter">
            <div className="bar-labels">
              <b>{show(latest.assisted_km, 'km')} avustettuna</b>
              <span>{show(latest.total_km, 'km')} yhteensä</span>
            </div>
            <i style={pctStyle(latest.share_percent)} />
          </div>
        </div>
      ) : (
        <Feedback kind="empty">Nollauksesta alkavia TAD-lukemia ei ole vielä saatavilla.</Feedback>
      )}
      {summary.data?.cut && <Feedback kind="partial" />}
      {rows.length > 0 && (
        <div className="tad-list">
          <h2>Viime ajot</h2>
          <div className="ride-card">
            <TripRows mode="tad" rows={rows} tad={summary.data?.tad ?? []} today={today} />
          </div>
        </div>
      )}
    </Drives>
  );
}

export function seasonal(rows: readonly ActivityItem[]) {
  const usable = rows.filter(
    (r) =>
      !r.event.data_loss && isDrive(r) && !isShort(r) && energyUsed(r) !== null && r.event.values.distance_km !== null,
  );
  const km = sum(usable).distance;
  const temps = usable.flatMap((x) => (x.mean_outside_c === null ? [] : [x.mean_outside_c]));
  return {
    n: usable.length,
    km,
    wh: km !== null && km > 0 ? Math.round((1000 * usable.reduce((n, r) => n + (energyUsed(r) ?? 0), 0)) / km) : null,
    temp: temps.length ? temps.reduce((n, v) => n + v, 0) / temps.length : null,
  };
}
function Bars({ groups }: { readonly groups: ReadonlyArray<readonly [string, ActivityItem[], string]> }) {
  const data = groups.map(([name, items, tone]) => ({ name, tone, ...seasonal(items) }));
  const max = Math.max(270, ...data.map((d) => d.wh ?? 0));
  return data.map((d) => (
    <div key={d.name} className={'season-row ' + d.tone}>
      <div>
        <strong>{d.name}</strong>
        <b>{show(d.wh, 'Wh/km', 0)}</b>
      </div>
      {d.wh !== null && d.wh >= 0 && <i style={pctStyle((100 * d.wh) / max)} />}
      <small>
        {d.n
          ? String(d.n) +
            (d.n === 1 ? ' ajo' : ' ajoa') +
            (d.temp === null ? '' : ' · keskimäärin ' + show(d.temp, '°C', 0))
          : 'Ei mitattuja ajoja'}
      </small>
    </div>
  ));
}
export function Statistics() {
  const today = useToday(),
    result = useJournal(today, 365);
  const [selected, select] = useState('');
  if (result.failed || result.pending || result.loadingMore) {
    return (
      <Drives tools={null}>
        <LoadState result={result} />
      </Drives>
    );
  }
  const all =
    result.data?.items.filter((x) => isDrive(x) && !isShort(x) && day(x.event.start) >= (result.data?.from ?? '')) ??
    [];
  const known = all.filter(
    (x) =>
      x.origin &&
      x.destination &&
      x.origin !== x.destination &&
      x.origin !== 'favorite' &&
      x.destination !== 'favorite',
  );
  const routes = [...Map.groupBy(known, tripName)].filter(([, group]) => group.length > 1);
  const items = routes.find(([name]) => name === selected)?.[1] ?? all;
  const inMonths = (months: readonly number[]) =>
    items.filter((x) => months.includes(Number(day(x.event.start).slice(5, 7))));
  const summer = inMonths([6, 7, 8]),
    winter = inMonths([12, 1, 2]),
    a = seasonal(summer).wh,
    b = seasonal(winter).wh;
  const diff = a === null || b === null ? null : b - a;
  const tools = (
    <span className="pick-month stat-select">
      <Glyph name="route" size={19} />
      <select
        aria-label="Reitti ja suunta"
        value={selected}
        onChange={(e) => {
          select(e.currentTarget.value);
        }}
      >
        <option value="">Kaikki reitit</option>
        {routes.map(([name]) => (
          <option key={name}>{name}</option>
        ))}
      </select>
      <Glyph name="down" size={16} />
    </span>
  );
  return (
    <Drives tools={tools}>
      <LoadState result={result} />
      <div className="stats-header">
        <h2>Kulutus</h2>
        <span>Viimeiset 365 päivää</span>
      </div>
      <div className="season-cards">
        <section>
          <h3>
            <Glyph name="outside" /> Kesä ja talvi
          </h3>
          <Bars
            groups={[
              ['Kesä', summer, 'summer'],
              ['Talvi', winter, 'winter'],
            ]}
          />
          <p>
            {diff === null
              ? 'Vertailu näkyy, kun molemmilta vuodenajoilta on ajoja.'
              : diff === 0
                ? 'Sama kulutus kesällä ja talvella.'
                : 'Talvella ' +
                  formatNumber(Math.abs(diff), 0) +
                  ' Wh/km ' +
                  (diff > 0 ? 'enemmän' : 'vähemmän') +
                  ' kuin kesällä.'}
          </p>
        </section>
        <section>
          <h3>
            <Glyph name="air" /> Esilämmitys talvella
          </h3>
          <Bars
            groups={[
              ['Esilämmitys havaittu', winter.filter(hasPreheat), 'heat'],
              ['Ei havaintoa', winter.filter((x) => !hasPreheat(x)), 'neutral'],
            ]}
          />
          <p>Lämpötila ja ajo-olosuhteet voivat myös selittää eroa.</p>
        </section>
      </div>
      <div className="stats-foot">
        {items.length} ajoa · {show(sum(items).distance, 'km', 0)}
      </div>
    </Drives>
  );
}
