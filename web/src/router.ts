// Protected page paths and public session boundaries.
import type { QueryClient } from '@tanstack/react-query';
import { createRouter, createRoute, lazyRouteComponent } from '@tanstack/react-router';

import { RouteUnavailable } from './auth/RouteUnavailable.js';
import { dashboardRoutes } from './routes/index.js';
import { loginRoute } from './routes/login.js';
import { logoutRoute } from './routes/logout.js';
import { protectedRoute } from './routes/protected.js';
import { rootRoute } from './routes/root.js';

const approve = createRoute({
  getParentRoute: () => rootRoute,
  path: '/vahvista',
  component: lazyRouteComponent(() => import('./auth/Approve.js'), 'Approve'),
});
const recover = createRoute({
  getParentRoute: () => rootRoute,
  path: '/palautus',
  component: lazyRouteComponent(() => import('./auth/Security.js'), 'Recovery'),
});
const routeTree = rootRoute.addChildren([
  loginRoute,
  logoutRoute,
  approve,
  recover,
  protectedRoute.addChildren(dashboardRoutes),
]);

export function createAppRouter(queryClient: QueryClient) {
  return createRouter({
    routeTree,
    scrollRestoration: true,
    context: { queryClient },
    // The default error view of TanStack Router prints the error text with
    // inline styles, which the content security policy blocks.
    defaultErrorComponent: RouteUnavailable,
  });
}

export type AppRouter = ReturnType<typeof createAppRouter>;

declare module '@tanstack/react-router' {
  interface Register {
    router: AppRouter;
  }
}
