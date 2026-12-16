import { useEffect } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Link, Outlet, useLocation } from '@tanstack/react-router';
import { useSession } from '../auth/session-snapshot.js';
import { formatClock, formatDayMonth, formatDateTime, formatDate } from '../format/format.js';
import { GoalProvider } from '../next-charge/goal.js';
import { fi } from '../i18n/fi.js';
import { Glyph } from '../ohjaamo/Glyph.js';
import { dashboard as t } from '../ohjaamo/labels.js';
import { snapshotQuery } from '../ohjaamo/queries.js';
import { ReloadBanner } from './ReloadBanner.js';

const sections = [
  ['/auto', t.auto, 'car'],
  ['/ajot', t.drives, 'route'],
  ['/parkissa', t.parked, 'park'],
  ['/energia', t.energy, 'energy'],
  ['/lataus', t.charge, 'charge'],
] as const;

function Updated() {
  const snapshot = useQuery(snapshotQuery);
  const client = useQueryClient();
  const at = snapshot.data?.vehicle.last_received_at;
  const stamp = at ? Date.parse(at) : null;
  const today =
    snapshot.data && stamp !== null && formatDate(Date.parse(snapshot.data.generated_at)) === formatDate(stamp);
  const old = snapshot.isError || snapshot.data?.vehicle.freshness === 'overdue';
  return (
    <button
      className="rail-time"
      data-stale={old}
      title={stamp === null ? t.refresh : formatDateTime(stamp)}
      onClick={() => {
        void client.invalidateQueries({ predicate: (q) => q.queryKey[0] !== 'detail', refetchType: 'active' });
      }}
    >
      <span className="visually-hidden">{t.refresh}. </span>
      <span>{old ? t.last : t.updated}</span>
      {stamp === null ? (
        <span>{snapshot.isPending ? '…' : '–'}</span>
      ) : (
        <time dateTime={at ?? undefined}>
          {today ? '' : formatDayMonth(stamp) + ' '}
          {formatClock(stamp)}
        </time>
      )}
    </button>
  );
}

function Brand() {
  return (
    <div className="brand">
      <Glyph name="mark" size={47} />
    </div>
  );
}

function Sidebar() {
  const path = useLocation({ select: (l) => l.pathname });
  useEffect(() => {
    // Bookmark names must differentiate pages without exposing a trip,
    // a location label or a vehicle observation in browser history.
    const extra: Record<string, string> = {
      '/turvallisuus': 'Turvallisuus',
      '/ajot/tad': t.tad,
      '/ajot/tilastot': t.stats,
      '/energia/ajokulutus': t.efficiency,
      '/energia/energiankaytto': t.usage,
      '/energia/akku': t.battery,
    };
    const title = extra[path] ?? sections.find(([to]) => path === to || path.startsWith(to + '/'))?.[1];
    document.title = title ? title + ' · Tesla' : 'Tesla';
    return () => {
      document.title = 'Tesla';
    };
  }, [path]);
  return (
    <header className="top-b">
      <Brand />
      <nav className="navigation" aria-label={fi.navLabel}>
        {sections.map(([to, label, icon]) => (
          <Link
            key={to}
            to={to}
            activeOptions={{ includeSearch: false }}
            aria-current={path === to || path.startsWith(to + '/') ? 'page' : undefined}
          >
            <Glyph name={icon} size={25} />
            <span>{label}</span>
          </Link>
        ))}
      </nav>
      <div className="rail-foot">
        <Updated />
        <Link className="security-link" to="/turvallisuus" title="Turvallisuus" aria-label="Turvallisuus">
          <Glyph name="watch" size={22} />
          <span>Turvallisuus</span>
        </Link>
      </div>
    </header>
  );
}

export function RootLayout() {
  const session = useSession();
  return (
    <>
      <a className="skip-link" href="#main">
        {fi.skipToContent}
      </a>
      <div id={session ? 'app' : undefined} className={session ? 'b' : 'auth-shell'}>
        {session ? <Sidebar /> : <Brand />}
        <main id="main" className="work" tabIndex={-1}>
          <ReloadBanner />
          {session ? (
            <GoalProvider>
              <Outlet />
            </GoalProvider>
          ) : (
            <Outlet />
          )}
        </main>
      </div>
    </>
  );
}
