import { createRoute, lazyRouteComponent, redirect } from '@tanstack/react-router';
import { LogoutButton } from '../auth/LogoutButton.js';
import { fi } from '../i18n/fi.js';
import { energySearch, historySearch } from '../ohjaamo/search.js';
import { protectedRoute } from './protected.js';

const getParentRoute = () => protectedRoute;
const index = createRoute({
  getParentRoute,
  path: '/',
  beforeLoad: () => {
    redirect({ to: '/auto', replace: true, throw: true });
  },
});

const car = createRoute({
  getParentRoute,
  path: '/auto',
  component: lazyRouteComponent(() => import('../ohjaamo/Car.js'), 'Car'),
});
const history = createRoute({
  getParentRoute,
  path: '/ajot',
  validateSearch: historySearch,
  component: lazyRouteComponent(() => import('../ohjaamo/Drives.js'), 'History'),
});
const tad = createRoute({
  getParentRoute,
  path: '/ajot/tad',
  component: lazyRouteComponent(() => import('../ohjaamo/Drives.js'), 'Assisted'),
});
const stats = createRoute({
  getParentRoute,
  path: '/ajot/tilastot',
  component: lazyRouteComponent(() => import('../ohjaamo/Drives.js'), 'Statistics'),
});
const drive = createRoute({
  getParentRoute,
  path: '/ajot/ajo',
  beforeLoad: ({ location, context }) => {
    if (!location.state.panel || !context.queryClient.getQueryData(['detail', location.state.panel]))
      redirect({ to: '/ajot', replace: true, throw: true });
  },
  component: lazyRouteComponent(() => import('../ohjaamo/DriveDetail.js'), 'DriveDetail'),
});
const parking = createRoute({
  getParentRoute,
  path: '/parkissa',
  validateSearch: historySearch,
  component: lazyRouteComponent(() => import('../ohjaamo/Parking.js'), 'Parking'),
});
const stay = createRoute({
  getParentRoute,
  path: '/parkissa/jakso',
  beforeLoad: ({ location, context }) => {
    if (!location.state.panel || !context.queryClient.getQueryData(['detail', location.state.panel]))
      redirect({ to: '/parkissa', replace: true, throw: true });
  },
  component: lazyRouteComponent(() => import('../ohjaamo/Parking.js'), 'StayDetail'),
});
const costs = createRoute({
  getParentRoute,
  path: '/energia',
  validateSearch: energySearch,
  component: lazyRouteComponent(() => import('../ohjaamo/Costs.js'), 'Costs'),
});
const efficiency = createRoute({
  getParentRoute,
  path: '/energia/ajokulutus',
  validateSearch: energySearch,
  component: lazyRouteComponent(() => import('../ohjaamo/Efficiency.js'), 'Efficiency'),
});
const usage = createRoute({
  getParentRoute,
  path: '/energia/energiankaytto',
  validateSearch: energySearch,
  component: lazyRouteComponent(() => import('../ohjaamo/Usage.js'), 'Usage'),
});
const battery = createRoute({
  getParentRoute,
  path: '/energia/akku',
  validateSearch: energySearch,
  component: lazyRouteComponent(() => import('../ohjaamo/Battery.js'), 'Battery'),
});
const charging = createRoute({
  getParentRoute,
  path: '/lataus',
  component: lazyRouteComponent(() => import('../next-charge/NextChargePage.js'), 'NextChargePage'),
});

// A direct, protected sign-out screen. Visiting a URL never revokes a session.
const security = createRoute({
  getParentRoute,
  path: '/turvallisuus',
  component: lazyRouteComponent(() => import('../auth/Security.js'), 'Security'),
});
const signOut = createRoute({
  getParentRoute,
  path: '/ulos',
  component: () => (
    <section className="page">
      <h1>{fi.logout}</h1>
      <LogoutButton />
    </section>
  ),
});
export const dashboardRoutes = [
  index,
  car,
  history,
  tad,
  stats,
  drive,
  parking,
  stay,
  costs,
  efficiency,
  usage,
  battery,
  charging,
  security,
  signOut,
] as const;
