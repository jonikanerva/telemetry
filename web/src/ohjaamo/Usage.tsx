import './usage.css';
import { useNavigate, useSearch } from '@tanstack/react-router';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap, type ActivityItem, type SinceChargeView } from 'telemetry-web-api-client';
import { formatDayMonth, formatNumber } from '../format/format.js';
import { Glyph } from './Glyph.js';
import { EnergyPage, Feedback, dayRanges } from './Shared.js';
import { periodNote } from '../since-charge/view-state.js';
import { snapshotQuery } from './queries.js';
import {
  numeric,
  dates,
  duration,
  hasPreheat,
  show,
  time,
  tripName,
  useJournal,
  useToday,
  type Journal,
} from './data.js';
import { useOpen } from './detail.js';
import { buildStays, stayName, type Stay } from './stays.js';
import { usePeriod, windowSummary } from './reports.js';

type Part = 'drive' | 'parked' | 'unknown';
const names = { drive: 'Ajossa', parked: 'Parkissa', unknown: 'Kohdistamatta' };
function signedChange(n: number | null) {
  return n === null ? null : -n;
}
function kwh(value: number | null) {
  return value === null ? '–' : formatNumber(value, Math.abs(value) < 1 ? 2 : Math.abs(value) >= 1000 ? 0 : 1);
}
export function parkingEquivalent(km: number | null, driving: number | null, idle: number | null) {
  return km !== null && km > 0 && driving !== null && driving > 0 && idle !== null && idle >= 0
    ? (km * idle) / driving
    : null;
}
export function usageValues(j: Journal, n: number, since: SinceChargeView | undefined) {
  const rolling = windowSummary(j, n || 30);
  const start = n === 0 ? (since?.charge?.end ?? since?.first?.at) : null;
  const floor = start ? Date.parse(start) : Date.parse(rolling.rows[0]?.from ?? j.latest);
  const trips = n
    ? rolling.drives
    : j.items.filter(
        (x) =>
          x.event.kind === 'drive' &&
          x.event.end !== null &&
          since?.drives.some((d) => d.included && d.start === x.event.start),
      );
  const stays = buildStays(j, true).filter((s) => Date.parse(s.until) > floor);
  const sinceDrives = since?.drives.filter((e) => e.included) ?? [];
  const drive = n ? rolling.moving : signedChange(since?.drive_kwh ?? null);
  const parked = n ? rolling.idle : signedChange(since?.parking_kwh ?? null);
  const unknown = n ? rolling.other : signedChange(since?.unassigned_kwh ?? null);
  const total = n ? (rolling.measured ? rolling.total : null) : signedChange(since?.net_kwh ?? null);
  const km = n ? rolling.km : (since?.covered_km ?? null);
  const partial = n
    ? rolling.partial || j.truncated
    : Boolean(
        since?.truncated ||
        since?.gaps.truncated ||
        since?.gaps.items.length ||
        since?.charge?.state === 'end_unknown' ||
        since?.charge?.data_loss ||
        [...(since?.drives ?? []), ...(since?.parking ?? []), ...(since?.unassigned ?? [])].some(
          (e) => e.data_loss || e.change_kwh === null,
        ),
      );
  const all = { drive, parked, unknown };
  // Shares describe only measured kWh. A missing category has no share.
  const valid =
    total !== null &&
    total > 0 &&
    Object.values(all).every((v) => v === null || v >= 0) &&
    Math.abs(Object.values(all).reduce<number>((sum, v) => sum + (v ?? 0), 0) - total) < 0.00001;
  const pct = (key: Part) => {
    const part = all[key];
    return valid && part !== null ? (100 * part) / total : null;
  };
  const after = j.items.find((i) => i.event.kind === 'charge' && i.event.start === since?.charge?.start)?.event.values
    .soc_end_percent;
  const distance = partial ? null : parkingEquivalent(km, drive, parked);
  // Match each rank to the same measured pieces used by the totals.
  const assigned = rolling.byEvent;
  function rideAmount(item: ActivityItem) {
    if (n) return assigned.get(item.event.start) ?? null;
    const event = sinceDrives.find((x) => x.start === item.event.start);
    return signedChange(event?.change_kwh ?? null);
  }
  function stayAmount(stay: Stay) {
    const values = n
      ? stay.items.filter((i) => i.event.kind === 'parked').flatMap((i) => assigned.get(i.event.start) ?? [])
      : (since?.parking ?? []).flatMap((e) =>
          e.included &&
          e.change_kwh !== null &&
          Date.parse(e.start) >= Math.max(floor, Date.parse(stay.start)) &&
          Date.parse(e.start) < Date.parse(stay.until)
            ? [-e.change_kwh]
            : [],
        );
    return values.length ? values.reduce((sum, e) => sum + e, 0) : null;
  }

  return {
    trips,
    stays,
    floor,
    all,
    total,
    km,
    partial,
    pct,
    start,
    after,
    distance,
    count: n ? trips.length : sinceDrives.length,
    rideAmount,
    hasPartialDrive: (entry: ActivityItem) =>
      n ? rolling.clippedDrives.has(entry.event.start) : Date.parse(entry.event.start) < floor,
    stayAmount,
  };
}

function Ranked({ stats, part }: { readonly stats: ReturnType<typeof usageValues>; readonly part: Part }) {
  const { trips, stays, floor } = stats;
  const open = useOpen();
  const drive = part === 'drive';
  if (part === 'unknown')
    return (
      <p className="use-note">
        Kaikkia mittausvälejä ei voi yhdistää varmasti ajoon tai pysäköintiin. Myös lyhyet siirrot tai viimeisen
        tapahtuman jälkeinen muutos voivat kuulua tähän.
      </p>
    );
  const { rideAmount, stayAmount } = stats;
  const list = (
    drive
      ? trips.map((r, index) => ({
          id: r.event.start,
          name: tripName(r),
          at: r.event.start,
          amount: rideAmount(r),
          index,
          caption: stats.hasPartialDrive(r) ? 'Osittainen mittaus' : show(r.event.values.distance_km, 'km'),
        }))
      : stays.map((s, index) => ({
          id: s.start,
          name: stayName(s),
          at: new Date(Math.max(floor, Date.parse(s.start))).toISOString(),
          amount: stayAmount(s),
          index,
          caption:
            duration(s.start, s.until) +
            (s.items.some(hasPreheat) ? ' · Lämmitys tai ilmastointi' : '') +
            (s.items.some((e) => e.sentry_at) ? ' · Sentry' : ''),
        }))
  )
    .filter((x) => x.amount !== null && x.amount > 0)
    .sort((a, b) => (b.amount ?? 0) - (a.amount ?? 0))
    .slice(0, 3);
  return (
    <>
      <h3>Eniten kuluttaneet {drive ? 'ajot' : 'pysäköinnit'}</h3>
      <div className="use-list">
        {list.length === 0 ? (
          <p className="use-note">Ei eriteltyjä tapahtumia.</p>
        ) : (
          list.map((x) => (
            <button
              type="button"
              className="use-event"
              key={x.id}
              data-return={(drive ? 'drive' : 'stay') + String(x.index)}
              onClick={() => {
                if (drive) open({ type: 'drive', rows: trips, index: x.index, tad: [], origin: 'Energiankäyttö' });
                else open({ type: 'stay', rows: stays, index: x.index, origin: 'Energiankäyttö' });
              }}
            >
              <span className="use-when">
                {formatDayMonth(Date.parse(x.at))} {time(x.at)}
              </span>
              <span className="use-place">
                {x.name}
                <span className="use-extra">{x.caption}</span>
              </span>
              <b>{show(x.amount, 'kWh', 2)}</b>
              <Glyph name="next" size={18} />
            </button>
          ))
        )}
      </div>
    </>
  );
}
function pctLabel(n: number | null) {
  return n === null ? '' : n > 0 && n < 1 ? 'alle 1 %' : show(n, '%', 0);
}
function Distribution({
  j,
  n,
  since,
}: {
  readonly j: Journal;
  readonly n: number;
  readonly since: SinceChargeView | undefined;
}) {
  const search = useSearch({ strict: false }),
    navigate = useNavigate();
  const active = search.osa === 'drive' || search.osa === 'parked' || search.osa === 'unknown' ? search.osa : null;
  const choose = (key: Part) => {
    void navigate({
      to: '.',
      search: { ...(search.jakso ? { jakso: search.jakso } : {}), ...(key === active ? {} : { osa: key }) },
      replace: true,
      resetScroll: false,
    });
  };
  const v = usageValues(j, n, since);
  const last = useQuery(snapshotQuery).data?.signals.Soc;
  const groups: Part[] = ['drive', 'parked', 'unknown'];
  const note = since ? periodNote(since) : null;
  if (v.total === null) return <Feedback kind="empty">{note ?? 'Ei riittävästi energialukemia.'}</Feedback>;
  return (
    <>
      <div className="use-summary">
        <strong className="use-total">
          {kwh(v.total)}
          <small>kWh</small>
        </strong>
        {v.partial && <span className="use-partial">Mitattu osuus</span>}
        {!n && v.after && last && numeric(last) !== null && Date.parse(last.created_at) > Date.parse(v.after.at) && (
          <span className="use-soc">
            <Glyph name="battery" size={22} />
            {show(v.after.value, '', 0)} → {show(numeric(last), '%', 0)}
          </span>
        )}
        <span className="use-date">
          {n
            ? dates(j.from, j.end)
            : v.start
              ? formatDayMonth(Date.parse(v.start)) + ' klo ' + time(v.start) + ' alkaen'
              : ''}
        </span>
      </div>
      {groups.some((k) => (v.pct(k) ?? 0) > 0) && (
        <div
          className="use-split"
          role="group"
          aria-label={v.partial ? 'Mitatun kulutuksen osuudet' : 'Kulutuksen osuudet'}
        >
          {groups.map((key) => {
            const value = v.pct(key);
            return value !== null && value > 0 ? (
              <button
                type="button"
                key={key}
                className={'use-part use-' + key}
                aria-label={names[key] + ' ' + pctLabel(value)}
                tabIndex={-1}
                style={{ width: String(value) + '%' }}
                onClick={() => {
                  choose(key);
                }}
              >
                {value >= 12 && key !== 'unknown' && <b>{pctLabel(value)}</b>}
              </button>
            ) : null;
          })}
        </div>
      )}
      <div className="use-choices">
        {(['drive', 'parked'] as const).map((key) => {
          const pct = v.pct(key);
          return (
            <button
              type="button"
              key={key}
              className={'use-group use-' + key}
              aria-controls="use-reveal"
              aria-expanded={key === active}
              onClick={() => {
                choose(key);
              }}
            >
              <span className="use-marker">
                <Glyph name={key === 'drive' ? 'car' : 'park'} size={24} />
              </span>
              <span className="use-block">
                <span className="use-label">
                  {names[key]}
                  {pct !== null && (
                    <span className={pct >= 12 ? 'visually-hidden' : 'use-small-pct'}>{pctLabel(pct)}</span>
                  )}
                </span>
                <strong>
                  {kwh(v.all[key])}
                  {v.all[key] !== null && <small>kWh</small>}
                </strong>
                <span className="use-caption">
                  {key === 'drive'
                    ? (v.km === null ? '' : show(v.km, 'km') + ' · ') +
                      String(v.count) +
                      (v.count === 1 ? ' ajo' : ' ajoa')
                    : v.distance === null
                      ? 'Ei ajomatka-arviota'
                      : '≈ ' + show(v.distance, 'km', 0) + ' ajoa'}
                </span>
              </span>
              <Glyph name="down" size={21} className="use-chevron" />
            </button>
          );
        })}
      </div>
      {v.all.unknown !== null && Math.abs(v.all.unknown) > 0.0001 && (
        <button
          type="button"
          className="use-other"
          aria-expanded={active === 'unknown'}
          onClick={() => {
            choose('unknown');
          }}
        >
          Kohdistamatta {show(v.all.unknown, 'kWh', 2)} {pctLabel(v.pct('unknown'))} <Glyph name="info" size={16} />
        </button>
      )}
      {v.partial && <p className="use-note">{note ?? 'Mittaukset kattavat osan jaksosta.'}</p>}
      {since?.drives.some((d) => d.included && d.before_departure) && (
        <p className="use-note">Ajosummaan sisältyy aikaa ennen lähtöä.</p>
      )}
      <div id="use-reveal" hidden={!active} className="use-reveal">
        {active && <Ranked part={active} stats={v} />}
      </div>
    </>
  );
}

export function Usage() {
  const { period, choose } = usePeriod(0);
  const today = useToday();
  const current = useQuery({
    queryKey: ['since-charge', today],
    enabled: period === 0,
    queryFn: async ({ signal }) => unwrap(await api.getSinceCharge(today, { signal })),
  });
  const ledger = useJournal(today, period || 30, 'stays');
  const error = ledger.failed || (period === 0 && current.isError);
  const since = period === 0 ? current.data : undefined;
  return (
    <EnergyPage className="usage-page">
      <div className="use-body">
        <section className="use-main">
          <div className="use-top">
            <h2>Akusta kului</h2>
            <div className="range-pick use-ranges" role="group" aria-label="Energiankäytön ajanjakso">
              {[0, ...dayRanges].map((p) => (
                <button
                  type="button"
                  key={p}
                  aria-pressed={p === period}
                  onClick={() => {
                    choose(p);
                  }}
                >
                  {p ? String(p) + ' pv' : 'Viime latauksesta'}
                </button>
              ))}
            </div>
          </div>
          {error ? (
            <Feedback
              kind="error"
              retry={() => {
                ledger.retry();
                if (!period) void current.refetch();
              }}
            />
          ) : ledger.data && !ledger.loadingMore && (period !== 0 || since) ? (
            <Distribution j={ledger.data} n={period} since={since} />
          ) : (
            <Feedback kind="loading" />
          )}
        </section>
      </div>
    </EnergyPage>
  );
}
