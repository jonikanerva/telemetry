import './car.css';
import { moduleRange } from './temperature.js';
import { Link } from '@tanstack/react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import type { VehicleSnapshot, Signal } from 'telemetry-web-api-client';
import { batteryQuery } from '../battery/battery-query.js';
import { tyres, pressurePsi, readingText } from '../vehicle/readings.js';
import { Glyph } from './Glyph.js';
import { Feedback } from './Shared.js';
import { dashboard as t } from './labels.js';
import { formatDateTimeNear } from '../format/format.js';
import { TripRows } from './TripRow.js';
import {
  flag,
  numeric,
  usePersonalRange,
  show,
  mile,
  useJournal,
  useToday,
  useExtras,
  isDrive,
  isShort,
} from './data.js';
import front from './assets/STUD_3QTR.png';
import side from './assets/STUD_SIDE.png';
import rear from './assets/STUD_REAR34.png';

const angles = [
  { src: front, title: 'Edestä' },
  { src: side, title: 'Sivulta' },
  { src: rear, title: 'Takaa' },
];
function Juniper() {
  const [active, select] = useState(0);
  return (
    <div className="showroom">
      <div className="floor" />
      <button
        type="button"
        className="turn"
        aria-label="Vaihda kuvakulmaa"
        onClick={() => {
          select((active + 1) % angles.length);
        }}
      >
        <span className="vehicle">
          <img src={angles[active]?.src} alt="Valkoinen Model Y Juniper" draggable={false} />
        </span>
      </button>
      <div role="group" className="angles" aria-label="Auton kuvakulma">
        {angles.map((angle, i) => (
          <button
            type="button"
            onClick={() => {
              select(i);
            }}
            key={angle.title}
            aria-pressed={i === active}
            aria-label={angle.title}
          />
        ))}
      </div>
    </div>
  );
}
function point(n: number, r: number) {
  const angle = ((135 + n * 2.7) * Math.PI) / 180;
  return [150 + Math.cos(angle) * r, 150 + Math.sin(angle) * r] as const;
}
function Dial({
  level,
  own,
  reason,
  rated,
  limit,
  observed,
}: {
  readonly level: number | null;
  readonly own: number | null;
  readonly reason: string | null;
  readonly rated: number | null;
  readonly limit: number | null;
  readonly observed: string | null;
}) {
  const arc = 'M' + point(0, 130).join(' ') + ' A130 130 0 1 1 ' + point(100, 130).join(' ');
  const tip = level === null ? null : point(level, 130);
  return (
    <Link className="dial-link" to="/energia/akku">
      <span className="visually-hidden">Varaushistoria, akku </span>
      <span className="dial">
        <svg viewBox="0 0 300 267" fill="none" aria-hidden="true">
          <defs>
            <linearGradient id="dial-tint" x1="0" x2="1" y1=".9" y2="0">
              <stop stopColor="#378dfb" />
              <stop offset="1" stopColor="#87ffdc" />
            </linearGradient>
          </defs>
          <path d={arc} strokeLinecap="round" strokeWidth="8" stroke="#455365" opacity=".65" />
          {level !== null && level > 0 && (
            <path
              d={arc}
              stroke="url(#dial-tint)"
              strokeWidth="8"
              strokeLinecap="round"
              pathLength="100"
              strokeDasharray={String(level) + ' 100'}
            />
          )}
          {Array.from({ length: 51 }, (_, i) => i * 2).map((n) => (
            <path
              key={n}
              d={'M' + point(n, 117).join(' ') + 'L' + point(n, n % 10 ? 113 : 107).join(' ')}
              stroke={level !== null && n <= level ? '#9cf8df' : '#8c9aaa'}
              opacity={n % 10 ? 0.6 : 0.97}
            />
          ))}
          {tip && <circle cx={tip[0]} cy={tip[1]} r="6" fill="white" stroke="#80ffdb" strokeWidth="3" />}
          {limit !== null && (
            <path
              d={'M' + point(limit, 123).join(' ') + 'L' + point(limit, 137).join(' ')}
              stroke="white"
              opacity=".75"
              strokeWidth="2.5"
            />
          )}
        </svg>
        <span className="dial-numbers">
          <span className="big-soc">
            {show(level, '', 0)}
            {level !== null && <span>%</span>}
          </span>
          <b>{show(own, 'km', 0)}</b>
        </span>
      </span>
      <span className="dial-notes">
        <span>{t.ownRange}</span>
        {reason !== null && <small>{reason}</small>}
        <span>
          {t.teslaRange} <b>{show(rated, 'km', 0)}</b>
        </span>
        {observed !== null && <small>Akkulukema {observed}</small>}
      </span>
    </Link>
  );
}
function TireReadings({ signals }: { readonly signals: VehicleSnapshot['signals'] }) {
  const flags = [signals.TpmsHardWarnings, signals.TpmsSoftWarnings];
  return (
    <div className="b-pressure">
      <span>Rengaspaineet · PSI</span>
      <div className="pressure">
        <svg className="axle" viewBox="0 0 46 64" fill="none" aria-hidden="true">
          <g stroke="currentColor" strokeWidth="1.6">
            <path d="M9 52 8 27l2-14c.5-3 4-6.5 8-7h10c4 .5 7.5 4 8 7l2 14-1 25q-1 6-6 6H15q-5 0-6-6Z" opacity=".53" />
            <path d="M13 21q10-4 20 0l-2 7q-8-1-16 0zM14 48l2-5h14l2 5q-9 3-18 0Z" opacity=".42" fill="currentColor" />
          </g>
          <g fill="currentColor">
            {[3, 38.5].map((x) => (
              <g key={x}>
                <rect x={x} y="12" width="4.5" height="12" rx="2" />
                <rect x={x} y="42" width="4.5" height="12" rx="2" />
              </g>
            ))}
          </g>
        </svg>
        {tyres.map(([key, title]) => {
          const bar = numeric(signals[key]);
          return (
            <b key={key} title={title}>
              <span className="visually-hidden">{title} </span>
              {bar === null ? '–' : show(pressurePsi(bar), '', 0)}
            </b>
          );
        })}
      </div>
      {flags
        .filter((s) => s?.value.kind === 'flags' && Object.values(s.value.flags).some(Boolean))
        .map((s) => (
          <p key={s?.received_at} className="tire-warning">
            Painevaroitus · {readingText(s?.value, 'flags')}
          </p>
        ))}
    </div>
  );
}

function CarState({ view }: { readonly view: VehicleSnapshot }) {
  const s = view.signals;
  const place = flag(s.LocatedAtHome) ? 'Kotona' : flag(s.LocatedAtWork) ? 'Työpaikalla' : null;
  const locked = flag(s.Locked);
  const inactive = view.vehicle.connection.state === 'disconnected' || view.vehicle.freshness === 'not_expected';
  return (
    <span className="parked">
      {place && (
        <>
          <Glyph name="home" size={17} />
          {place}
        </>
      )}
      {locked !== null && (
        <span className="lockstate">
          {place && <i />}
          {locked && <Glyph name="locked" size={16} />}
          {locked ? 'Lukittu' : 'Lukitsematta'}
        </span>
      )}
      {inactive && <span>· Levossa tai offline</span>}
    </span>
  );
}

function installed(signal: Signal | null) {
  return signal?.value.kind === 'text' && !signal.value.truncated ? signal.value.text.split(' ')[0] : null;
}
export function Car() {
  const client = useQueryClient();
  const today = useToday();
  const current = useJournal(today, 30);
  const { snapshot, tesla, level, levelAt, personal } = usePersonalRange(current);
  const extra = useExtras(today, 30, 'tad');
  const battery = useQuery(batteryQuery('24h'));
  const view = snapshot.data,
    s = view?.signals;
  const tadVersion = extra.data?.softwareVersion;
  const carVersion = installed(s?.Version ?? null);
  const odo = numeric(s?.Odometer);
  const rows = current.data?.items.filter((x) => isDrive(x) && !isShort(x)).slice(0, 3) ?? [];
  if (!view)
    return (
      <section className="page">
        <h1>Model Y</h1>
        {snapshot.isPending ? (
          <Feedback kind="loading" />
        ) : (
          <Feedback
            kind="error"
            retry={() => {
              void snapshot.refetch();
            }}
          />
        )}
      </section>
    );
  return (
    <section className="b-home">
      <header className="b-top">
        <div>
          <h1>Model Y</h1>
          <CarState view={view} />
        </div>
      </header>
      {snapshot.isError || view.vehicle.freshness === 'overdue' ? (
        <Feedback kind="partial">{t.overdue}</Feedback>
      ) : view.vehicle.last_received_at === null ? (
        <Feedback kind="empty" />
      ) : null}
      {extra.isError && <Feedback kind="partial">TAD-tietoja ei saatu.</Feedback>}
      <div className="cockpit">
        <Dial
          level={level}
          own={personal.km}
          reason={personal.reason}
          rated={tesla}
          limit={numeric(s?.ChargeLimitSoc)}
          observed={levelAt && formatDateTimeNear(Date.parse(levelAt), Date.parse(view.generated_at))}
        />
        <Juniper />
        <div className="b-readouts">
          <div className="instruments">
            <div className="temps">
              <div>
                <Glyph name="car" />
                <span>Sisällä</span>
                <b>{show(numeric(s?.InsideTemp), '°C')}</b>
              </div>
              <div>
                <Glyph name="outside" />
                <span>Ulkona</span>
                <b>{show(numeric(s?.OutsideTemp), '°C')}</b>
              </div>
              <div>
                <Glyph name="battery" />
                <span>Akku</span>
                <b>{moduleRange(battery.data)}</b>
              </div>
            </div>
            <div className="odometer">
              <Glyph name="odometer" />
              <span>Matkamittari</span>
              <b>{show(odo === null ? null : odo * mile, 'km', 0)}</b>
            </div>
          </div>
          <TireReadings signals={view.signals} />
        </div>
      </div>
      {(carVersion || tadVersion || flag(s?.SoftwareUpdateAvailable)) && (
        <div className="b-versions">
          <div className="versions">
            {carVersion && (
              <div>
                <span>Auto</span>
                <b>{carVersion}</b>
              </div>
            )}
            {tadVersion && (
              <div>
                <span>TAD</span>
                <b>{tadVersion}</b>
              </div>
            )}
            {flag(s?.SoftwareUpdateAvailable) && (
              <div>
                <span>Päivitys</span>
                <b>{installed(view.signals.SoftwareUpdateVersion) ?? 'Saatavilla'}</b>
              </div>
            )}
          </div>
        </div>
      )}
      <div className="b-latest">
        <div className="section-title">
          <h2>Viime ajot</h2>
          <Link to="/ajot" search={client.getQueryData(['short-drives']) ? { lyhyet: true } : {}} className="alltrips">
            Kaikki ajot <Glyph name="arrow" size={18} />
          </Link>
        </div>
        {current.failed ? (
          <Feedback kind="error" retry={current.retry} />
        ) : current.pending ? (
          <Feedback kind="loading" />
        ) : rows.length === 0 ? (
          <Feedback kind="empty">Ei ajoja viimeisten 30 päivän aikana.</Feedback>
        ) : (
          <div className="b-trips">
            <TripRows rows={rows} tad={extra.data?.tad ?? []} mode="auto" today={today} />
          </div>
        )}
        {current.data?.cut && <p className="inline-note">Viimeisten 30 päivän mittauksissa on katkoja.</p>}
      </div>
    </section>
  );
}
