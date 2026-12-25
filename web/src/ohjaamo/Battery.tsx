import './battery.css';
import { useQuery } from '@tanstack/react-query';
import type { Series, ActivityItem } from 'telemetry-web-api-client';
import { batteryQuery } from '../battery/battery-query.js';
import { formatDate, formatDateTime, formatDayMonth, formatClock } from '../format/format.js';
import { EnergyPage, Feedback, keys, Range } from './Shared.js';
import { Glyph } from './Glyph.js';
import { Plot, type Dot } from './Plot.js';
import { usePeriod, grouping } from './reports.js';
import { chargeQuery, show, usePersonalRange, useToday, useJournal, day, dates } from './data.js';
import { dashboard as t } from './labels.js';
import { chartSummary } from '../chart/summary.js';
import { moduleRange } from './temperature.js';

export function batteryDots(series: Series, n: number, items: readonly ActivityItem[], date: string) {
  const charges = items
    .filter((i) => i.event.kind === 'charge' && i.event.state !== 'end_unknown')
    .map((i) => [Date.parse(i.event.start), i.event.end ? Date.parse(i.event.end) : Infinity] as const);
  const result: Dot[] = [];
  for (const raw of series.segments) {
    const points = raw.filter((p) => n !== 1 || day(p.at) === date);
    if (n <= 30) {
      points.forEach((p, index) => {
        const at = Date.parse(p.at),
          prev = points[index - 1];
        result.push({
          at,
          value: p.last,
          join: index > 0,
          charging: prev !== undefined && charges.some(([from, to]) => from < at && to > Date.parse(prev.at)),
        });
      });
    } else {
      const groups = Map.groupBy(points, (p) => (n === 365 ? grouping(day(p.at), 90) : day(p.at)));
      for (const group of groups.values()) {
        const point = group.at(-1);
        if (!point) continue;
        const low = group.reduce((v, p) => Math.min(v, p.min), point.min);
        const high = group.reduce((v, p) => Math.max(v, p.max), point.max);
        result.push({ at: Date.parse(point.at), value: point.last, low, high, join: false });
      }
    }
  }
  return result;
}
function Capacity({ series, value }: { readonly series: Series; readonly value: number | null }) {
  const points = series.segments.flat();
  const monthly = Map.groupBy(points, (p) => day(p.at).slice(0, 7));
  return (
    <details className="capacity">
      <summary>
        <span>
          <Glyph name="battery" size={19} /> Nimelliskapasiteetti
        </span>
        <strong>{show(value, 'kWh')}</strong>
        <Glyph name="down" size={19} className="expand-arrow" />
      </summary>
      <div className="capacity-stats">
        {monthly.size ? (
          [...monthly].reverse().map(([key, rows]) => (
            <span key={key}>
              {Number(key.slice(5, 7))}/{key.slice(0, 4)}
              <b>{show(rows.at(-1)?.last, 'kWh')}</b>
            </span>
          ))
        ) : (
          <span>Ei mittauksia tällä jaksolla.</span>
        )}
      </div>
    </details>
  );
}
function RangeBasis({
  range,
  capacity,
}: {
  readonly range: ReturnType<typeof usePersonalRange>;
  readonly capacity: number | null | undefined;
}) {
  const { snapshot, recent, use, levelAt, personal } = range;
  const signals = snapshot.data?.signals;
  const stamp = (at: string | null | undefined) => (at ? formatDateTime(Date.parse(at)) : '–');
  const window = recent.data?.range;
  const rows = [
    ['Aikaväli', window ? dates(day(window.from), day(window.to)) : '–'],
    ['Mukana olevat ajot', use ? String(use.count) + ' (pois jätetty ' + String(use.excluded) + ')' : '–'],
    ['Matka yhteensä', show(use?.km, 'km')],
    ['Pisin ajo', use?.count ? show(use.longest, 'km') : '–'],
    ['Ajokulutus', show(use?.rate, 'Wh/km', 0)],
    ['Arvioitu käyttökapasiteetti', show(capacity, 'kWh')],
    ['Energiaa nykyisellä varauksella', show(personal.kwh, 'kWh')],
    ['Akkulukema', stamp(levelAt)],
    ['Teslan arvion lukema', stamp(signals?.RatedRange?.created_at)],
  ] as const;
  return (
    <details className="range-basis">
      <summary>
        Miten toimintamatka on arvioitu?
        <Glyph name="down" size={19} className="expand-arrow" />
      </summary>
      <dl>
        {rows.map(([label, value]) => (
          <div key={label}>
            <dt>{label}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <p>
        <b>{t.ownRange}</b> kertoo, kuinka pitkälle nykyinen varaus riittää, jos kulutus pysyy viimeisten 30 päivän
        ajojen tasolla. Kulutus on ajojen akkuenergian nettomuutos jaettuna niiden yhteismatkalla. Käyttökapasiteetti
        sovitetaan samanaikaisista varaustason ja jäljellä olevan energian mittauksista.
      </p>
      <p>
        Mukana ovat päättyneet, vähintään kilometrin ajot, joiden matka ja energia on mitattu ilman tallennettua katkoa.
        Pysäköinnin kulutus ei kuulu arvioon, mutta osa lähtöä edeltävästä esilämmityksestä voi näkyä kulutuksessa.
        Pisintä mukana olevaa ajoa pidemmistä matkoista ei ole näyttöä.
      </p>
      <p>
        <b>{t.teslaRange}</b> on auton ilmoittama nimellinen toimintamatka kilometreinä.
      </p>
    </details>
  );
}
export function Battery() {
  const today = useToday();
  const { period, choose } = usePeriod(7, true);
  const history = useQuery(batteryQuery(keys[period || 7]));
  const current = useJournal(today, 30);
  const range = usePersonalRange(current);
  const { snapshot, level, tesla, personal } = range;
  const report = history.data?.report;
  const charging = useQuery(chargeQuery({ end: today, days: '30' }));
  const latest = charging.data?.sessions
    .filter((c) => c.event.state === 'ended')
    .sort((a, b) => Date.parse(b.event.start) - Date.parse(a.event.start))[0];
  const efficiency = latest?.efficiency_percent;
  const dots =
    report?.state === 'available' ? batteryDots(report.charts.soc, period, current.data?.items ?? [], today) : [];
  const from =
    period === 1
      ? Date.parse(current.data?.days.at(-1)?.from ?? report?.range.from ?? '')
      : Date.parse(report?.range.from ?? '');
  const to = Date.parse(report?.range.to ?? '');
  const long = period > 30;
  const field = report?.state === 'available' ? report.tiles.nominal_full_pack_energy.reading : null;
  const last = report?.state === 'available' ? report.tiles.soc : null;
  const visible = level ?? (last?.state === 'value' ? last.value : null);
  const tickLabels = [0, 0.25, 0.5, 0.75, 1].map((x) => {
    const at = from + (to - from) * x;
    return { x, label: !Number.isFinite(at) ? '' : period === 1 ? formatClock(at) : formatDayMonth(at) };
  });
  return (
    <EnergyPage className="battery-page">
      {snapshot.data && (snapshot.isError || snapshot.data.vehicle.freshness === 'overdue') && (
        <Feedback kind="partial">{t.overdue}</Feedback>
      )}
      <article className="battery-card">
        <div className="history-top">
          <h2>Varaustaso</h2>
          <Range ranges={[1, 7, 30, 90, 365]} value={period} choose={choose} />
        </div>
        {history.isError ? (
          <Feedback
            kind="error"
            retry={() => {
              void history.refetch();
            }}
          />
        ) : history.isPending ? (
          <Feedback kind="loading" />
        ) : report?.state === 'available' ? (
          <>
            <div className="history-sums">
              <div className="soc-big">
                <b>{show(visible, '', 0)}</b>
                <span>%</span>
              </div>
              <div className="distance-est">
                <strong>{show(personal.km, 'km', 0)}</strong>
                <span>{t.ownRange}</span>
                {personal.reason !== null && <small>{personal.reason}</small>}
              </div>
              <div className="distance-est">
                <strong>{show(tesla, 'km', 0)}</strong>
                <span>{t.teslaRange}</span>
              </div>
              <span className="span-label">
                {period === 1 ? formatDate(to) : dates(day(report.range.from), day(report.range.to))}
              </span>
            </div>
            {report.gaps.items.length || report.gaps.truncated ? (
              <Feedback kind="partial">Varaushistoriassa on mittauskatkoja.</Feedback>
            ) : null}
            <p className="visually-hidden">
              {chartSummary(
                report.charts.soc,
                report.charts.soc.segments.flat().filter((p) => period !== 1 || day(p.at) === today),
                { count: report.gaps.items.length, truncated: report.gaps.truncated },
                report.charts.soc.unit,
                to,
              ).join(' ')}
            </p>
            <Plot
              title="Varaushistoria"
              tracks={[{ title: 'Varaus', color: 'var(--accent)', dots }]}
              unit="%"
              range={[0, 100]}
              from={from}
              to={to}
              ticks={tickLabels}
              highlightGain
            />
            <div className="history-key">
              <span className={long ? 'range-key' : ''}>
                <i />
                {long ? (period === 365 ? 'Viikoittainen vaihteluväli' : 'Päivittäinen vaihteluväli') : 'Varaustaso'}
              </span>
              {!long && (
                <span className="charging-key">
                  <i />
                  Lataus
                </span>
              )}
            </div>
          </>
        ) : (
          <Feedback kind="empty" />
        )}
      </article>
      <section className="battery-more" aria-label="Akun tiedot">
        {report?.state === 'available' && (
          <Capacity
            series={report.charts.nominal_full_pack_energy}
            value={field?.state === 'value' ? field.value : null}
          />
        )}
        <div className="battery-cell">
          <span>
            <Glyph name="therm" size={19} /> Akun lämpötila
          </span>
          <strong>{moduleRange(history.data)}</strong>
        </div>
        {efficiency != null && efficiency >= 0 && efficiency <= 100 && (
          <div className="battery-cell">
            <span>
              <Glyph name="charge" size={19} /> Viime latauksen häviö
            </span>
            <strong>
              {!latest?.grid_complete && '≈ '}
              {show(100 - efficiency, '%')}
            </strong>
          </div>
        )}
      </section>
      <RangeBasis range={range} capacity={current.data?.capacity} />
      {charging.isError && <Feedback kind="partial">Edellisen latauksen tietoja ei saatu.</Feedback>}
    </EnergyPage>
  );
}
