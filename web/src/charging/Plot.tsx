import { Fragment, useState } from 'react';
import { linearScale, valueDomain } from '../chart/geometry.js';
import { formatClock, formatNumber } from '../format/format.js';
import { fi } from '../i18n/fi.js';
import { stamp } from './view-state.js';

type Dot = { readonly at: string; readonly join: boolean; readonly value: number; readonly percent?: number };
type Series = { readonly name: string; readonly points: readonly Dot[] };
type Props = {
  readonly label: string;
  readonly lines: readonly Series[];
  readonly bounds: readonly [number, number];
  readonly axis: 'time' | 'percent';
  readonly band?: readonly [number, number] | undefined;
};

export function Plot({ label, lines, bounds, axis, band }: Props) {
  const values = lines.flatMap((line) => line.points.map((p) => p.value));
  if (values.length === 0)
    return (
      <p className="events-note">
        {label} · {fi.inspectEmpty}
      </p>
    );
  const x = linearScale(bounds, [0, 1000]).at;
  const {
    domain: [low, high],
  } = valueDomain(values, null);
  const y = linearScale([low, high], [110, 5]).at;
  const tick = (v: number) => (axis === 'time' ? formatClock(v) : formatNumber(v) + ' %');
  return (
    <figure className="charge-plot" aria-label={label}>
      <figcaption>{label}</figcaption>
      <div className="plot-area">
        <div className="plot-scale" aria-hidden="true">
          <span>{formatNumber(high, 2)}</span>
          <span>{formatNumber((high + low) / 2, 2)}</span>
          <span>{formatNumber(low, 2)}</span>
        </div>
        <svg viewBox="0 0 1000 115" preserveAspectRatio="none" role="img" aria-label={label}>
          {band === undefined ? null : (
            <rect className="plot-band" x={x(band[0])} y="0" width={x(band[1]) - x(band[0])} height="115" />
          )}
          <path className="plot-grid" d="M0 5H1000 M0 57.5H1000 M0 110H1000 M250 5V110 M500 5V110 M750 5V110" />
          {lines.map(({ name, points }, i) => (
            <path
              key={name}
              className={i === 0 ? 'plot-primary' : 'plot-secondary'}
              vectorEffect="non-scaling-stroke"
              d={points
                .map(
                  (p) =>
                    (p.join ? 'L' : 'M') +
                    x(p.percent ?? Date.parse(p.at)).toFixed(2) +
                    ' ' +
                    y(p.value).toFixed(2) +
                    (p.join ? '' : 'h0'),
                )
                .join('')}
            />
          ))}
        </svg>
        <div className="plot-ticks" aria-hidden="true">
          <span>{tick(bounds[0])}</span>
          <span>{tick((bounds[0] + bounds[1]) / 2)}</span>
          <span>{tick(bounds[1])}</span>
        </div>
      </div>
      <Readings label={label} lines={lines} axis={axis} />
    </figure>
  );
}

function Readings({ label, lines, axis }: Pick<Props, 'label' | 'lines' | 'axis'>) {
  const [open, setOpen] = useState(false);
  return (
    <details
      className="chart-table"
      onToggle={(e) => {
        setOpen(e.currentTarget.open);
      }}
    >
      <summary>{fi.tableShow}</summary>
      {open ? (
        <div className="table-scroll" tabIndex={0} role="region" aria-label={label}>
          {lines.map(({ name, points }) => (
            <table key={name}>
              <caption>{name}</caption>
              <thead>
                <tr>
                  <th scope="col">{fi.tableTime}</th>
                  {axis === 'percent' ? <th scope="col">{fi.chargeLevel}</th> : null}
                  <th scope="col">{fi.tableValue}</th>
                </tr>
              </thead>
              <tbody>
                {points.map((p, i) => (
                  <Fragment key={p.at}>
                    {!p.join && i > 0 ? (
                      <tr className="table-break">
                        <td colSpan={axis === 'percent' ? 3 : 2}>{fi.tableSegmentBreak}</td>
                      </tr>
                    ) : null}
                    <tr>
                      <td>{stamp(p.at)}</td>
                      {p.percent === undefined ? null : <td>{formatNumber(p.percent, 3)}</td>}
                      <td>{formatNumber(p.value, 3)}</td>
                    </tr>
                  </Fragment>
                ))}
              </tbody>
            </table>
          ))}
        </div>
      ) : null}
    </details>
  );
}
