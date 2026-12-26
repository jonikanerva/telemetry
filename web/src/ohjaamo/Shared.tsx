import type { ReactNode } from 'react';
import { Link } from '@tanstack/react-router';
import { dashboard as t } from './labels.js';

export const dayRanges = [7, 30, 90, 365] as const;
export type Days = (typeof dayRanges)[number];
export const keys = { 1: '24h', 7: '7d', 30: '30d', 90: '90d', 365: '1y' } as const;

export function Range({
  value,
  choose,
  ranges = dayRanges,
  first = t.today,
}: {
  readonly value: number;
  readonly choose: (value: number) => void;
  readonly ranges?: readonly number[];
  readonly first?: string;
}) {
  return (
    <div className="range-pick" role="group" aria-label={t.range}>
      {ranges.map((n) => (
        <button
          type="button"
          key={n}
          aria-pressed={n === value}
          onClick={() => {
            choose(n);
          }}
        >
          {n <= 1 ? first : String(n) + ' pv'}
        </button>
      ))}
    </div>
  );
}
export function Feedback({
  kind,
  children,
  retry,
}: {
  readonly kind: 'loading' | 'empty' | 'partial' | 'error';
  readonly children?: ReactNode;
  readonly retry?: (() => void) | undefined;
}) {
  const text = { loading: t.loading, empty: t.empty, partial: t.truncated, error: t.failure };
  return (
    <div className="report-state" role={kind === 'error' ? 'alert' : 'status'} data-kind={kind}>
      <span>{children ?? text[kind]}</span>
      {retry && (
        <button type="button" onClick={retry}>
          {t.retry}
        </button>
      )}
    </div>
  );
}
export function PreviewNotice({ query }: { readonly query: { isError: boolean; refetch: () => Promise<unknown> } }) {
  if (!query.isError) return null;
  return (
    <Feedback
      kind="partial"
      retry={() => {
        void query.refetch();
      }}
    >
      Paikkatietojen haku epäonnistui.
    </Feedback>
  );
}
const tabs = [
  ['/energia', t.cost],
  ['/energia/ajokulutus', t.efficiency],
  ['/energia/energiankaytto', t.usage],
  ['/energia/akku', t.battery],
] as const;
export function EnergyPage({ children, className }: { readonly children: ReactNode; readonly className: string }) {
  return (
    <section className={'energy-page ' + className}>
      <header className="intro">
        <h1>{t.energy}</h1>
      </header>
      <nav className="subnav" aria-label={t.energy}>
        {tabs.map(([to, label]) => (
          <Link key={to} to={to} activeOptions={{ exact: true, includeSearch: false }}>
            {label}
          </Link>
        ))}
      </nav>
      {children}
    </section>
  );
}
