import './charge.css';
import { useContext, type CSSProperties } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap, type NextCharge } from 'telemetry-web-api-client';
import { formatClock, formatDuration, formatFixed, formatNumber, formatDateTimeNear } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Glyph } from '../ohjaamo/Glyph.js';
import { Feedback } from '../ohjaamo/Shared.js';
import { dashboard } from '../ohjaamo/labels.js';
import { day, reach, show, useRange, useJournal } from '../ohjaamo/data.js';
import { Goal, stops, selectedIndex } from './goal.js';
import { planLifetime } from './view-state.js';

const bands = {
  very_cheap: ['best', 'Todella halpaa'],
  cheap: ['good', 'Halpaa'],
  medium: ['normal', 'Keskihintaista'],
  expensive: ['high', 'Kallista'],
} as const;
export function NextChargePage() {
  const query = useQuery({
    queryKey: ['next-charge'],
    queryFn: async ({ signal }) => unwrap(await api.getNextCharge({ signal })),
    staleTime: ({ state }) => planLifetime(state.data, state.dataUpdatedAt),
    gcTime: 0,
    refetchOnWindowFocus: true,
  });
  const retry = () => {
    void query.refetch();
  };
  const plan = query.data;
  if (!query.isPending && !query.isError && !query.isStale && plan?.battery) {
    return <Calculator plan={plan} level={plan.battery.percent} retry={retry} />;
  }
  return (
    <div className="charging-view">
      <header className="charge-top">
        <h1>{dashboard.charge}</h1>
      </header>
      {query.isPending ? (
        <Feedback kind="loading" />
      ) : query.isError ? (
        <Feedback kind="error" retry={retry} />
      ) : plan?.battery && query.isStale ? (
        <Feedback kind="partial" retry={retry}>
          {fi.planExpired}
        </Feedback>
      ) : (
        <Feedback kind="empty" retry={retry}>
          {fi.planNoBattery}
        </Feedback>
      )}
    </div>
  );
}
function Calculator({
  plan,
  level,
  retry,
}: {
  readonly plan: NextCharge;
  readonly level: number;
  readonly retry: () => void;
}) {
  const [goal, choose] = useContext(Goal);
  const { rate, tesla, level: observed } = useRange();
  const capacity = useJournal(day(plan.generated_at), 30).data?.capacity;
  const levels = stops(level);
  const index = selectedIndex(levels, goal);
  const target = levels[index] ?? level;
  const answer = plan.targets.find((t) => t.percent === target);
  const reached = index === 0;
  const quote = answer?.recommendation;
  const offer = !reached && quote?.state === 'offer' ? quote : null;
  const stale = plan.battery?.fresh !== true;
  const rating = offer && !stale ? bands[offer.band] : null;
  const finish = offer ? Math.ceil(Date.parse(offer.to) / 60000) * 60000 : 0;
  const duration = offer ? finish / 60000 - Math.floor(Date.parse(offer.from) / 60000) : null;
  const timing = duration === null ? null : Math.max(1, duration) * 60000;
  const chargeRate = rate === null ? null : rate / (1 - plan.loss_percent / 100);
  const cost100 = offer && chargeRate !== null ? (offer.average_cents_kwh * chargeRate) / 1000 : null;
  const km = (n: number) => reach(capacity == null ? null : (n * capacity) / 100, rate);
  const before = km(level),
    after = km(target);
  const difference = before === null || after === null ? null : Math.round(after) - Math.round(before);
  const tone = rating?.[0] ?? 'reached';
  const fill = String(levels.length === 1 ? 0 : (100 * index) / (levels.length - 1)) + '%';
  const style: CSSProperties & { '--target-fill': string } = { '--target-fill': fill };
  const endpoint = (n: number, now: boolean) => (
    <div
      className={'battery-endpoint ' + (now ? 'now' : 'offer')}
      role="group"
      aria-label={now ? 'Nykyinen varaus' : 'Valittu varaustaso'}
    >
      <div className="reading-pair">
        <b>
          {show(n, '', 1)}
          <span> %</span>
        </b>
        <span>{show(km(n), 'km', 0)}</span>
      </div>
      {tesla !== null && observed !== null && observed > 0 && (
        <small>Teslan arvio {show((n * tesla) / observed, 'km', 0)}</small>
      )}
    </div>
  );
  return (
    <section className="charging-view" data-band={tone} style={style} aria-labelledby="calc-title">
      <header className="charge-top">
        <h1 id="calc-title">{dashboard.charge}</h1>
        {stale && plan.battery && (
          <button type="button" className="stale-plan" onClick={retry}>
            Viimeisin lukema {formatDateTimeNear(Date.parse(plan.battery.at), Date.parse(plan.generated_at))} ·{' '}
            {fi.refresh}
          </button>
        )}
      </header>
      <div className="decision" id="answer" aria-live="polite" aria-atomic="true">
        <div className="price-outcome">
          <div className="price-grade">
            {rating ? (
              rating[0] === 'best' ? (
                <span className="best-icon" aria-hidden="true">
                  🤑
                </span>
              ) : (
                <i className="price-light" aria-hidden="true" />
              )
            ) : null}
            {reached
              ? stale
                ? 'Viimeisin varaus'
                : 'Tavoite saavutettu'
              : (rating?.[1] ?? (offer ? 'Arvio' : 'Hinta puuttuu'))}
          </div>
          <div className="price-big">
            {reached ? '0,00' : offer ? formatFixed(offer.euros, 2) : '–'}
            {(offer || reached) && <span> €</span>}
          </div>
          <div className="price-sub">
            {reached ? (
              'Ei ladattavaa'
            ) : offer ? (
              <>
                <span>{formatFixed(offer.average_cents_kwh, 2)} c/kWh</span>
                {cost100 !== null && (
                  <>
                    <i />
                    <span>{formatFixed(cost100, 2)} €/100 km</span>
                  </>
                )}
              </>
            ) : (
              <button type="button" className="no-quote" onClick={retry}>
                {quote && quote.state !== 'offer' ? fi.planStates[quote.state] : fi.planStates.unavailable}
              </button>
            )}
          </div>
        </div>
        <div className="time-outcome">
          <div className="time-label">
            <Glyph name="time" size={24} />
            <span>Latausaika</span>
          </div>
          <div className="time-big">
            {offer ? (
              <span className="clock-range">
                <time dateTime={offer.from}>{formatClock(Date.parse(offer.from))}</time>{' '}
                <span className="clock-dash">–</span> <time dateTime={offer.to}>{formatClock(finish)}</time>
              </span>
            ) : (
              '–'
            )}
          </div>
          <div className="time-sub">{reached ? '0 min' : timing !== null ? formatDuration(timing) : '–'}</div>
        </div>
      </div>
      <div className="charge-controls">
        <div className="endpoints">
          {endpoint(level, true)}
          <div className="added-range">
            <div className="connector" />
            <span>{difference !== null ? (difference > 0 ? '+' : '') + formatNumber(difference, 0) + ' km' : '–'}</span>
            <div className="connector" />
            <Glyph name="next" size={16} />
          </div>
          {endpoint(target, false)}
        </div>
        <div className="switch-target">
          <div className="slider-rail">
            <div className="slider-bed" aria-hidden="true">
              <div className="slider-fill" />
              {levels.map((n, i) => (
                <i key={n} style={{ left: String((100 * i) / Math.max(levels.length - 1, 1)) + '%' }} />
              ))}
            </div>
            <input
              type="range"
              min="0"
              max={levels.length - 1}
              step="1"
              value={index}
              id="target"
              disabled={levels.length === 1}
              onChange={(event) => {
                choose(levels[event.currentTarget.valueAsNumber] ?? level);
              }}
              aria-label="Lataustavoite"
              aria-valuetext={show(target, '%')}
            />
          </div>
          <div className="target-taps" role="group" aria-label="Valitse lataustavoite">
            {levels.map((n) => (
              <button
                type="button"
                key={n}
                onClick={() => {
                  choose(n);
                }}
                aria-pressed={n === target}
              >
                {show(n, '%')}
              </button>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
