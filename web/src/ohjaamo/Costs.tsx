import './costs.css';
import { useState, type CSSProperties } from 'react';
import { formatFixed, formatNumber } from '../format/format.js';
import { Glyph } from './Glyph.js';
import { EnergyPage, Feedback, dayRanges } from './Shared.js';
import { dates, show, useJournal, useToday, type Journal } from './data.js';
import { costGaps, costGroups, tickDate, usePeriod, windowSummary } from './reports.js';
import { useInspection } from './inspect.js';

const modes = [
  { key: 'amount', label: 'Latauskulut', unit: '€' },
  { key: 'grid', label: 'Ladattu kotona', unit: 'kWh' },
  { key: 'rate', label: 'Keskihinta', unit: 'c/kWh' },
] as const;
type Mode = (typeof modes)[number];
function Value({
  value,
  unit,
  precision = 2,
}: {
  readonly value: number | null;
  readonly unit: string;
  readonly precision?: number;
}) {
  return value === null ? (
    '–'
  ) : (
    <>
      {formatFixed(value, precision)}
      <small>{unit}</small>
    </>
  );
}
function Chart({ period, summary }: { readonly period: number; readonly summary: ReturnType<typeof windowSummary> }) {
  const [metric, set] = useState<Mode>(modes[0]);
  const bars = costGroups(summary.rows, period);
  const cursor = useInspection(bars.length);
  const selection = cursor.active === null ? null : bars[cursor.active];
  const values = bars.map((b) => b[metric.key] ?? 0);
  const max = Math.max(0, ...values),
    min = Math.min(0, ...values);
  const factor = Math.pow(10, Math.floor(Math.log10((max - min || 1) / 3)));
  const step = ([1, 1.5, 2, 2.5, 3, 4, 5, 6, 8, 10].find((n) => n * factor >= (max - min) / 3) ?? 10) * factor;
  const lo = Math.floor(min / step),
    hi = Math.max(lo + 1, Math.ceil(max / step));
  const percent = (n: number) => (100 * (n / step - lo)) / (hi - lo);
  const selected = selection ?? summary.charge;
  const gaps = costGaps(selected);
  const start = summary.rows[0]?.date,
    end = summary.rows.at(-1)?.date;
  return (
    <section className="cost-graph" id="home-costs">
      <div className="cost-heading">
        <h2>Kotilataukset</h2>
        <div role="group" className="range-pick cost-modes" aria-label="Pylväiden mittari">
          {modes.map((m) => (
            <button
              type="button"
              key={m.key}
              aria-pressed={metric === m}
              aria-label={m.label + ', ' + m.unit}
              onClick={() => {
                set(m);
              }}
            >
              {m.unit}
            </button>
          ))}
        </div>
      </div>
      <div className="cost-readout" aria-live="polite">
        <span className="cost-date">{selection?.label ?? (start && end ? dates(start, end) : '')}</span>
        <div className="cost-values">
          {selected.grid > 0 ? (
            modes.map((m) =>
              !selection && m.key === 'amount' ? null : (
                <span className={'cost-figure' + (metric === m ? ' emphasis' : '')} key={m.key}>
                  <Value value={selected[m.key]} unit={m.unit} precision={m.key === 'grid' ? 1 : 2} />
                  {m.key === 'amount' && selected.partial && (
                    <em>{selected.amount === null ? 'Hinta puuttuu' : 'Osasumma'}</em>
                  )}
                </span>
              ),
            )
          ) : (
            <span className="cost-empty">{selected.partial ? 'Mittaus puuttuu' : 'Ei kotilatausta'}</span>
          )}
        </div>
        {cursor.pinned !== null && (
          <button type="button" data-cost-clear="" onClick={cursor.clear} aria-label="Palaa jakson yhteenvetoon">
            <Glyph name="close" size={18} />
          </button>
        )}
      </div>
      <div
        className={'cost-axis' + (selection ? ' inspecting' : '')}
        data-cost-unit={modes.indexOf(metric)}
        data-cost-span={period}
      >
        <div className="cost-grid" aria-hidden="true">
          {Array.from({ length: hi - lo + 1 }, (_, i) => (i + lo) * step).map((n) => (
            <span
              className={'cost-line' + (n === 0 ? ' base' : '')}
              key={n}
              style={{ bottom: String(percent(n)) + '%' }}
            >
              <span>{show(n, metric.unit, 2)}</span>
            </span>
          ))}
        </div>
        <div className="cost-bars" role="group" aria-label={metric.label} {...cursor.group}>
          {bars.map((g, i) => {
            const n = g[metric.key],
              p = percent(n ?? 0),
              base = percent(0);
            const style: CSSProperties & { '--base': string; '--h': string } = {
              '--base': String(Math.min(p, base)) + '%',
              '--h': String(Math.abs(p - base)) + '%',
            };
            const last = bars.length - 1,
              edge = i === 0 || i === last;
            const tick = period !== 30 || edge || i % 5 === 0;
            const compact =
              period === 7 || edge || (period === 30 ? i === 10 || i === 20 : i % 3 === 0 && i < last - 1);
            const cls = [
              'cost-bar',
              g.cut ? 'incomplete' : '',
              g.grid ? 'charged' : '',
              g.grid > 0 && n === null ? 'unknown' : '',
              i === cursor.active ? 'inspected' : '',
            ].join(' ');
            return (
              <button
                key={g.key}
                {...cursor.item(i)}
                style={style}
                className={cls}
                aria-label={g.label + ', ' + show(n, metric.unit, 2) + (g.partial ? ', osittainen' : '')}
              >
                <i />
                {tick && (
                  <span className={'cost-tick' + (compact ? '' : ' tick-wide')} aria-hidden="true">
                    {tickDate(g.first, period, edge)}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      </div>
      {gaps.length > 0 && <p className="cost-gaps">{gaps.join(' ')}</p>}
    </section>
  );
}

function Comparison({
  data,
  loading,
  failed,
}: {
  readonly data: Journal;
  readonly loading: boolean;
  readonly failed: boolean;
}) {
  const { period, choose } = usePeriod(30),
    [help, toggle] = useState(false);
  const summaries = dayRanges.map((n) => ({ n, s: windowSummary(data, n) }));
  const selected = summaries.find(({ n }) => n === period)?.s ?? windowSummary(data, period);
  const missing = (n: number) => n > 30 && (loading || failed);
  const placeholder = failed ? '–' : '…';
  return (
    <>
      <section className="cost-overview" aria-label="Kulutus ja kotilatauskulut">
        <div className="cost-compare" role="group" aria-label="Valitse kaavion ajanjakso">
          <div className="cost-labels">
            <span>
              <span className="wide-name">Viimeiset</span>
              <span className="short-name">Jakso</span>
            </span>
            <span>
              <span className="wide-name">Kotilataukset</span>
              <span className="short-name">Kotona</span>
            </span>
            <span>Kulutus</span>
            <button
              type="button"
              aria-expanded={help}
              aria-controls="cost-method"
              title="Miten kulutus ja hinta-arvio lasketaan?"
              onClick={() => {
                toggle(!help);
              }}
            >
              <span className="wide-name">Arvio / 100 km</span>
              <span className="short-name">≈ €/100 km</span>
              <Glyph name="info" size={17} />
            </button>
          </div>
          {summaries.map(({ n, s }) => {
            const c = s.charge;
            return (
              <button
                key={n}
                type="button"
                className="cost-range"
                disabled={failed && n > 30}
                aria-pressed={period === n}
                aria-controls="home-costs"
                onClick={() => {
                  choose(n);
                }}
              >
                <span className="cost-span">
                  {n} <span className="wide-name">päivää</span>
                  <span className="short-name">pv</span>
                </span>
                <b className="cost-euros">
                  <span className="visually-hidden">Kotilataukset </span>
                  {missing(n) ? (
                    placeholder
                  ) : (
                    <>
                      <Value value={c.amount} unit="€" />
                      {c.partial && (
                        <em>{c.amount !== null ? 'Osasumma' : c.pricePartial ? 'Hinta puuttuu' : 'Mittaus puuttuu'}</em>
                      )}
                    </>
                  )}
                </b>
                <span className="cost-use">
                  <span className="visually-hidden">Kulutus </span>
                  {missing(n) ? (
                    placeholder
                  ) : (
                    <>
                      <Value value={s.measured ? s.total : null} precision={s.total < 100 ? 1 : 0} unit="kWh" />
                      {s.partial && s.measured && <em>Osasumma</em>}
                    </>
                  )}
                </span>
                <span className="cost-normal">
                  <span className="visually-hidden">Arvio sadalle kilometrille </span>
                  {missing(n) ? placeholder : <Value value={s.per100} unit="€" />}
                  {!missing(n) && s.per100 !== null && c.partialLoss && (
                    <>
                      <sup aria-hidden="true">*</sup>
                      <span className="visually-hidden"> Lataushäviö arvioitu osasta ladattua energiaa</span>
                    </>
                  )}
                  {!missing(n) && s.per100 !== null && s.driveOnly && <em>Vain ajot</em>}
                </span>
              </button>
            );
          })}
        </div>
        {summaries.some(({ n, s }) => !missing(n) && s.per100 !== null && s.charge.partialLoss) && (
          <p className="cost-loss-note">* Lataushäviö on arvioitu osasta ladattua energiaa.</p>
        )}
        <div hidden={!help || missing(period)} className="cost-method" id="cost-method">
          <div>
            <strong>Kulutus</strong>
            <p>
              {selected.driveOnly && selected.batteryPer100 !== null
                ? 'Arviossa vain kokonaan mitatut ajot.'
                : 'Ajot ja pysäköinti, myös esilämmitys.'}{' '}
              {selected.batteryPer100 !== null
                ? formatNumber(selected.estimateKm, 0) + ' km · ' + show(selected.batteryPer100, 'kWh / 100 km')
                : ''}
            </p>
          </div>
          <div>
            <strong>Arvio / 100 km</strong>
            <p>
              {selected.gridPer100 === null
                ? 'Laskenta perustuu kulutukseen, lataushäviöön ja kotilatausten keskihintaan.'
                : show(selected.gridPer100, 'kWh / 100 km') + ' lataushäviöineen.'}{' '}
              {selected.per100 === null ? 'Arvioon tarvitaan riittävät mittaukset.' : show(selected.per100, '€', 2)}
              {selected.per100 !== null &&
                (selected.partial || selected.charge.partial) &&
                (selected.charge.pricePartial
                  ? ' Arvio perustuu mitattuun kulutukseen ja hinnoiteltuun osuuteen.'
                  : ' Arvio perustuu mitattuun osuuteen.')}
            </p>
          </div>
        </div>
      </section>
      {missing(period) ? (
        failed ? null : (
          <Feedback kind="loading" />
        )
      ) : (
        <Chart key={period} period={period} summary={selected} />
      )}
    </>
  );
}

export function Costs() {
  const today = useToday(),
    history = useJournal(today, 365, 'prices');
  return (
    <EnergyPage className="cost-page">
      {history.failed ? (
        <Feedback kind="error" retry={history.retry} />
      ) : history.pending ? (
        <Feedback kind="loading" />
      ) : null}
      {history.data?.cut && <Feedback kind="partial" />}
      {history.data && (history.data.items.length || history.data.days.some((d) => d.usage.length > 0)) ? (
        <Comparison data={history.data} loading={history.loadingMore} failed={history.failed} />
      ) : history.loadingMore ? (
        <Feedback kind="loading" />
      ) : !history.pending && !history.failed ? (
        <Feedback kind="empty" />
      ) : null}
    </EnergyPage>
  );
}
