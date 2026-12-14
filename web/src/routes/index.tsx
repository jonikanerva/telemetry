// Canonicalise the selection only after the parent has checked the session.
// A reload and Back then restore the date even after local midnight.
import { createRoute, redirect } from '@tanstack/react-router';
import { OverviewPage } from '../overview/OverviewPage.js';
import { validateSelection, todayInHelsinki } from '../overview/selection.js';
import { protectedRoute } from './protected.js';

export const indexRoute = createRoute({
  getParentRoute: () => protectedRoute,
  path: '/',
  validateSearch: validateSelection,
  beforeLoad: ({ location }) => {
    // Router merges the validated keys over the original search. Inspect
    // the raw input so dropped values cannot survive that merge.
    const search = validateSelection(location.search);
    const today = todayInHelsinki(Date.now());
    const end = search.end !== undefined && search.end <= today ? search.end : today;
    const days = search.days ?? 7;
    if (search.end !== end || search.days !== days || Object.keys(location.search).length !== 2) {
      redirect({ to: '/', search: { end, days }, replace: true, throw: true });
    }
    return { current: { end, days }, today };
  },
  component: Overview,
});

function Overview() {
  const { current, today } = indexRoute.useRouteContext();
  return <OverviewPage current={current} today={today} />;
}
