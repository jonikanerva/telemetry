import { useState } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';
import type { ChargeDetail, ChargesView, DcPoint } from 'telemetry-web-api-client';
import { FailureNotice } from '../battery/BatteryPage.js';
import { failureReason } from '../battery/view-state.js';
import { formatDateTime, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { dayCounts } from '../overview/OverviewPage.js';
import type { Selection } from '../overview/selection.js';
import { toViewState } from '../view-state.js';
import { Plot } from './Plot.js';
import { Temperatures } from './Session.js';
import { comparisonNote, elapsed, stamp } from './view-state.js';

type SelectionProps = {
  readonly observedAt: string;
  readonly current: Selection;
  readonly selected: ChargeDetail;
  readonly items: readonly ChargeDetail[];
};
export function Comparison({ observedAt, current, selected, items }: SelectionProps) {
  const [other, choose] = useState('');
  const choices = items.filter((s) => s.mode === 'dc' && s.event.start !== selected.event.start);
  const partner = choices.find((s) => s.event.start === other);
  return (
    <section className="events dc-panel" aria-labelledby="dc-heading">
      <div className="period-heading">
        <h2 id="dc-heading">{fi.compareHeading}</h2>
        {choices.length === 0 ? null : (
          <label>
            {fi.compareOther}
            <select
              value={partner?.event.start ?? ''}
              onChange={(e) => {
                choose(e.currentTarget.value);
              }}
            >
              <option value="">{fi.comparePrompt}</option>
              {choices.map((s) => (
                <option key={s.event.start} value={s.event.start}>
                  {stamp(s.event.start)}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>
      {choices.length === 0 ? <p>{fi.compareMissing}</p> : null}
      {partner === undefined ? null : (
        <CompareRead
          observedAt={observedAt}
          current={current}
          first={selected.event.start}
          second={partner.event.start}
        />
      )}
    </section>
  );
}

type Pair = { readonly first: string; readonly second: string };
function CompareRead({
  observedAt,
  current,
  first,
  second,
}: Pair & { readonly current: Selection; readonly observedAt: string }) {
  const { end, days } = current;
  const query = useQuery({
    queryKey: ['charges', end, days, first, second, observedAt],
    queryFn: async ({ signal }) =>
      unwrap(await api.getCharges({ end, days: dayCounts[days], first, second }, { signal })),
  });
  const state = toViewState(query);
  if (state.kind === 'loading') return <p role="status">{fi.chargesLoading}</p>;
  if (state.kind === 'unavailable')
    return <FailureNotice reason={failureReason(query.error)} title={fi.unavailableTitle} />;
  return <Overlay view={state.data} first={first} second={second} />;
}

function Overlay({ view, first, second }: Pair & { readonly view: ChargesView }) {
  const pair = view.comparison;
  const note = comparisonNote(pair);
  if (pair === null) return <p role="status">{note}</p>;
  const series = (at: string, rows: DcPoint[]) => ({
    name: stamp(at),
    points: rows.map((p) => ({ ...p, value: p.kw })),
  });
  const lines = [series(first, pair.first), series(second, pair.second)];
  const levels = lines.flatMap((line) => line.points.map((p) => p.percent));
  const shared = pair.shared;
  return (
    <>
      {note === null && shared !== null ? (
        <div className="dc-band" role="status">
          <span>{fi.compareShared}</span>
          <strong>
            {formatNumber(shared.from_percent, 2)}–{formatNumber(shared.to_percent, 2)} %
          </strong>
        </div>
      ) : (
        <p role="status">{note}</p>
      )}
      <div className="dc-pair">
        {[first, second].map((at, i) => {
          const item = view.sessions.find((s) => s.event.start === at);
          return (
            <div key={at}>
              <b>{formatDateTime(Date.parse(at))}</b>
              {shared === null ? null : (
                <p>
                  {fi.compareElapsed} ·{' '}
                  <strong>{elapsed(i === 0 ? shared.first_seconds : shared.second_seconds)}</strong>
                </p>
              )}
              {item === undefined ? null : <Temperatures item={item} />}
            </div>
          );
        })}
      </div>
      {levels.length === 0 ? null : (
        <Plot
          label={fi.comparePower}
          lines={lines}
          axis="percent"
          bounds={[Math.min(...levels), Math.max(...levels)]}
          band={shared === null ? undefined : [shared.from_percent, shared.to_percent]}
        />
      )}
      <p className="events-note">{fi.compareRule}</p>
    </>
  );
}
