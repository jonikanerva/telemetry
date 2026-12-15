import './plan.css';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';
import type { ChargeTarget, NextCharge } from 'telemetry-web-api-client';
import { FailureNotice } from '../battery/BatteryPage.js';
import vehicle from '../battery/vehicle.svg';
import { failureReason } from '../battery/view-state.js';
import { formatClock, formatDateTime, formatDuration, formatFixed, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { Icon } from '../shell/Icon.js';
import { toViewState } from '../view-state.js';
import { coverage, euros, headline, observation, planLifetime, reference, savings, timeRange } from './view-state.js';
import type { Offer } from './view-state.js';

const markers = { very_cheap: '🤑🤑🤑', cheap: '🟢', medium: '🟠', expensive: '🔴' };

export function NextChargePage() {
  const query = useQuery({
    queryKey: ['next-charge'],
    queryFn: async ({ signal }) => unwrap(await api.getNextCharge({ signal })),
    staleTime: ({ state }) => planLifetime(state.data, state.dataUpdatedAt),
    gcTime: 0,
    refetchOnWindowFocus: true,
  });
  const state = toViewState(query);
  return (
    <section className="plan" aria-labelledby="plan-title">
      <div className="plan-header">
        <h1 id="plan-title">{fi.plan}</h1>
        <span role="status">
          {state.kind === 'loading'
            ? fi.planLoading
            : query.isFetching
              ? fi.refreshing
              : state.kind === 'data'
                ? fi.fetchedAt(formatClock(Date.parse(state.data.generated_at)))
                : fi.loadFailed}
        </span>
        <button
          type="button"
          className="refresh"
          aria-label={fi.refresh}
          disabled={query.isFetching}
          onClick={() => {
            void query.refetch();
          }}
        >
          <Icon name="refresh" />
          <span>{fi.refresh}</span>
        </button>
      </div>
      {state.kind === 'unavailable' ? (
        <FailureNotice title={fi.unavailableTitle} reason={failureReason(query.error)} />
      ) : null}
      {state.kind === 'data' ? (
        query.isStale ? (
          <p role="status" className="notice notice-error">
            {fi.planExpired}
          </p>
        ) : (
          <Comparison plan={state.data} />
        )
      ) : null}
    </section>
  );
}

function Comparison({ plan }: { readonly plan: NextCharge }) {
  const comparison = reference(plan);
  const limitLabel = plan.limit?.fresh === false ? fi.planLastLimit : fi.planLimit;
  const primary = plan.targets.find((t) => t.car_limit)?.recommendation;
  const band = plan.battery?.fresh && plan.limit?.fresh && primary?.state === 'offer' ? primary.band : undefined;
  return (
    <>
      <div className="plan-lead" data-band={band}>
        <div className="plan-car">
          <img src={vehicle} width="510" height="207" alt="" />
          <Icon name="charge" />
        </div>
        <div className="plan-level">
          <span>{plan.battery?.fresh === false ? fi.planLastLevel : fi.planLevel}</span>
          <strong>{plan.battery === null ? fi.notYet : formatNumber(plan.battery.percent) + ' %'}</strong>
        </div>
        <div className="plan-answer">
          <h2>{headline(plan)}</h2>
          {comparison === null ? null : <span>{comparison}</span>}
          {band === undefined ? null : <Rating band={band} />}
          {plan.connection.state === 'disconnected' ? <span>{fi.planDisconnected}</span> : null}
        </div>
      </div>
      <div className="plan-observations">
        <span>
          {fi.planLevel} {observation(plan.battery)}
        </span>
        <span>
          {limitLabel} {observation(plan.limit)}
        </span>
      </div>
      <div className="plan-targets">
        {plan.targets.map((target) => (
          <Target target={target} limitLabel={limitLabel} key={target.percent} />
        ))}
      </div>
      <div className="plan-notes">
        <b>{coverage(plan.published)}</b>
        <span>
          {fi.planModel(
            formatNumber(plan.capacity_kwh, 2),
            formatNumber(plan.power_kw, 2),
            formatNumber(plan.loss_percent, 2),
          )}
        </span>
        <span>{fi.planNote(formatDateTime(Date.parse(plan.deadline)), plan.reserve_minutes)}</span>
      </div>
    </>
  );
}

function Rating({ band }: { readonly band: Offer['band'] }) {
  return (
    <strong className="plan-rating" data-band={band}>
      <span aria-hidden="true">{markers[band]}</span> {fi.planBands[band]}
    </strong>
  );
}

function Target({ target, limitLabel }: { readonly target: ChargeTarget; readonly limitLabel: string }) {
  const offer = target.recommendation;
  return (
    <section className="plan-target" data-limit={target.car_limit}>
      <h2>
        {formatNumber(target.percent)} % {target.car_limit ? <span>{limitLabel}</span> : null}
      </h2>
      {offer.state === 'offer' ? (
        <>
          <div className="plan-window">
            <span>{fi.planRange}</span> <b>{timeRange(offer)}</b>
          </div>
          <div className="plan-money">
            <strong>{euros(offer.euros)}</strong>
            <span>{fi.planAverage(formatFixed(offer.average_cents_kwh, 2))}</span>
          </div>
          <span className="plan-need">{fi.planWindowCost(euros(offer.window_euros))}</span>
          <Rating band={offer.band} />
        </>
      ) : (
        <b className="plan-reason">{fi.planStates[offer.state]}</b>
      )}
      {offer.state === 'reached' ? null : (
        <>
          <span className="plan-need">
            {fi.planAmounts(formatNumber(target.grid_kwh, 2), formatDuration(target.minutes * 60000))}
          </span>
          <div className="plan-now">
            {target.now_euros === null ? null : <span>{fi.planNowPrice(euros(target.now_euros))}</span>}
            {offer.state === 'offer' ? <b>{savings(offer)}</b> : null}
          </div>
        </>
      )}
    </section>
  );
}
