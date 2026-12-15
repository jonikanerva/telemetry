import { useState } from 'react';
import type { ChargeDetail, EventReading } from 'telemetry-web-api-client';
import { formatDate, formatDateTime, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { measured } from '../overview/view-state.js';
import { Plot } from './Plot.js';
import { costLabel, duration, peak, stamp } from './view-state.js';

type Props = { readonly item: ChargeDetail };

export function Session({ item }: Props) {
  const { event, mode, place } = item;
  const { soc_start_percent: start, soc_end_percent: end, energy_change_kwh: gain } = event.values;
  const stop = event.end ?? event.portions.at(-1)?.to ?? event.start;
  const bounds = [
    Date.parse(event.start),
    Math.max(
      Date.parse(stop),
      ...[item.soc_percent, item.ac_power, item.dc_kw].map((p) => Date.parse(p.at(-1)?.at ?? stop)),
    ),
  ] as const;
  const plots = [
    { name: fi.chargeAcPower, points: item.ac_power, show: mode === 'ac' || item.ac_power.length > 0 },
    { name: fi.chargeDcPower, points: item.dc_kw, show: mode === 'dc' || item.dc_kw.length > 0 },
    { name: fi.chargeLevel, points: item.soc_percent, show: true },
  ];
  return (
    <section className="events charge-session" aria-labelledby="session-title">
      <div className="period-heading">
        <h2 id="session-title" aria-live="polite">
          {fi.chargeModes[mode]} · {fi.chargePlaces[place]}
        </h2>
        <span>
          {formatDateTime(Date.parse(event.start))} –{' '}
          {event.end === null ? duration(item) : formatDateTime(Date.parse(event.end))}
        </span>
      </div>
      <dl className="charge-metrics">
        <div>
          <dt>
            {fi.chargeWhole} · {fi.journalEnergy.toLocaleLowerCase('fi')}
          </dt>
          <dd>{measured(gain, 'kWh', true)}</dd>
        </div>
        <div>
          <dt>{fi.inspectSoc}</dt>
          <dd>
            {fi.socChange(
              start === null ? fi.notYet : formatNumber(start.value),
              end === null ? fi.notYet : formatNumber(end.value),
            )}
          </dd>
        </div>
        <div>
          <dt>{fi.journalDuration}</dt>
          <dd>{event.end === null ? fi.notYet : duration(item)}</dd>
        </div>
        <div>
          <dt>{mode === 'ac' ? fi.chargeAcPeak : fi.chargePeak}</dt>
          <dd>{peak(item)}</dd>
        </div>
      </dl>
      <div className="charge-cost">
        <strong>{costLabel(item.cost)}</strong>
        {item.cost.state === 'estimate' && item.grid_kwh !== null ? (
          <>
            <span>{fi.costCoverage(formatNumber(item.cost.priced_kwh, 3), formatNumber(item.grid_kwh, 3))}</span>
            {item.cost.complete ? null : <span>{fi.costPartial}</span>}
            <span>{fi.costBasis}</span>
          </>
        ) : null}
      </div>
      {event.data_loss ? <p className="day-loss">{fi.journalLoss}</p> : null}
      {item.pauses > 0 ? <p>{fi.chargePause(item.pauses)}</p> : null}
      {mode === 'unknown' && item.ac_power.length === 0 && item.dc_kw.length === 0 ? (
        <p>
          {fi.chargePeak} · {fi.inspectEmpty}
        </p>
      ) : null}
      {plots
        .filter((plot) => plot.show)
        .map((plot) => (
          <Plot key={plot.name} lines={[plot]} bounds={bounds} label={plot.name} axis="time" />
        ))}
      <p className="events-note">
        {fi.chargeBreak} {item.ac_power.length > 0 ? fi.chargeAcUnit : null}
      </p>
      <h3>
        {fi.journalParts} · {fi.journalEnergy.toLocaleLowerCase('fi')}
      </h3>
      {event.portions.map((p) => (
        <div className="journal-portion" key={p.from}>
          <span>{formatDate(Date.parse(p.from))}</span>
          <b>
            {p.values.energy_change_kwh === null ? fi.incomplete : measured(p.values.energy_change_kwh, 'kWh', true)}
          </b>
        </div>
      ))}
      <dl className="charge-input">
        <div>
          <dt>{!item.grid_complete && item.grid_kwh !== null ? fi.chargeGridPartial : fi.chargeGrid}</dt>
          <dd>{measured(item.grid_kwh, 'kWh')}</dd>
        </div>
        <div>
          <dt>{fi.chargeEfficiency}</dt>
          <dd>{measured(item.efficiency_percent, '%')}</dd>
        </div>
      </dl>
      {item.grid_decreased ? <p className="day-loss">{fi.chargeGridReset}</p> : null}
      <p className="events-note">
        {mode === 'dc' ? fi.chargeDcInput : item.grid_kwh === null ? fi.chargeMissingInput : fi.chargeInput}
      </p>
      {item.efficiency_percent === null ? <p className="events-note">{fi.chargeNoEfficiency}</p> : null}

      <Evidence item={item} />
    </section>
  );
}

function reading(r: EventReading | null, unit: string) {
  return r === null ? fi.notYet : measured(r.value, unit) + ' · ' + stamp(r.at);
}

export function Temperatures({ item }: Props) {
  return (
    <div className="charge-temperatures">
      <p>{fi.chargeTemperatures}</p>
      <div>
        {fi.inspectCold} · {reading(item.module_min, '°C')}
      </div>
      <div>
        {fi.inspectHot} · {reading(item.module_max, '°C')}
      </div>
    </div>
  );
}

function Evidence({ item }: Props) {
  const [open, setOpen] = useState(false);
  return (
    <details
      className="chart-table"
      onToggle={(e) => {
        setOpen(e.currentTarget.open);
      }}
    >
      <summary>{fi.chargeReadings}</summary>
      {open ? (
        <>
          <p>{fi.chargeBattery}</p>
          <dl className="journal-values">
            <div>
              <dt>{fi.energyFirst}</dt>
              <dd>{reading(item.energy_start, 'kWh')}</dd>
            </div>
            <div>
              <dt>{fi.energyLast}</dt>
              <dd>{reading(item.energy_end, 'kWh')}</dd>
            </div>
            <div>
              <dt>{fi.journalSocStart}</dt>
              <dd>{reading(item.event.values.soc_start_percent, '%')}</dd>
            </div>
            <div>
              <dt>{fi.journalSocEnd}</dt>
              <dd>{reading(item.event.values.soc_end_percent, '%')}</dd>
            </div>
          </dl>
          <Temperatures item={item} />
          {item.intervals.length === 0 ? null : (
            <div className="table-scroll" tabIndex={0} role="region" aria-label={fi.chargeGridIntervals}>
              <table>
                <caption>{fi.chargeGridIntervals}</caption>
                <thead>
                  <tr>
                    <th scope="col">{fi.journalStart}</th>
                    <th scope="col">{fi.journalEnd}</th>
                    <th scope="col">{fi.chargeGrid}</th>
                  </tr>
                </thead>
                <tbody>
                  {item.intervals.map((i) => (
                    <tr key={i.from}>
                      <td>{stamp(i.from)}</td>
                      <td>{stamp(i.to)}</td>
                      <td>{formatNumber(i.kwh, 4)} kWh</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </>
      ) : null}
    </details>
  );
}
