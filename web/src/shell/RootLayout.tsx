// The layout of every page: a skip link, the header, the main landmark,
// and the footer with the time zone of all times. While a session exists,
// the header has the navigation and the logout button.
import { Link, Outlet } from '@tanstack/react-router';

import { LogoutButton } from '../auth/LogoutButton.js';
import { useSession } from '../auth/session-snapshot.js';
import { DEFAULT_RANGE } from '../battery/range.js';
import { fi } from '../i18n/fi.js';
import { Icon } from './Icon.js';
import { ReloadBanner } from './ReloadBanner.js';

export function RootLayout() {
  // The cached session body only; the layout sends no request.
  const session = useSession();
  return (
    <>
      <a className="skip-link" href="#main">
        {fi.skipToContent}
      </a>
      <header className="app-header">
        <div className="app-bar">
          <span className="app-name">
            <Icon name="pulse" />
            {fi.appName}
            {session === undefined ? null : <span className="vehicle-name">{fi.model}</span>}
          </span>
          {session === undefined ? null : <LogoutButton />}
        </div>
        {session === undefined ? null : (
          <nav className="app-nav" aria-label={fi.navLabel}>
            <Link to="/" activeOptions={{ exact: true, includeSearch: false }} className="app-nav-link">
              <Icon name="overview" />
              {fi.overview}
            </Link>
            <Link
              to="/battery"
              search={{ range: DEFAULT_RANGE }}
              activeOptions={{ includeSearch: false }}
              className="app-nav-link"
            >
              <Icon name="battery" />
              {fi.navBattery}
            </Link>
            <Link
              to="/consumption"
              search={{ range: DEFAULT_RANGE }}
              activeOptions={{ includeSearch: false }}
              className="app-nav-link"
            >
              <Icon name="consumption" />
              {fi.navConsumption}
            </Link>
          </nav>
        )}
      </header>
      <ReloadBanner />
      <main id="main" className="app-main" tabIndex={-1}>
        <Outlet />
      </main>
      <footer className="app-footer">
        <p>{fi.footerTimeZone}</p>
      </footer>
    </>
  );
}
