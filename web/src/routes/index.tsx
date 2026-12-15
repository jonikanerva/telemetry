// Canonicalise the selection only after the parent has checked the session.
// A reload and Back then restore the date even after local midnight.
import { createRoute, redirect } from '@tanstack/react-router';
import { ChargesPage } from '../charging/ChargesPage.js';
import { OverviewPage } from '../overview/OverviewPage.js';
import { validateSelection, todayInHelsinki } from '../overview/selection.js';
import { SinceChargePage } from '../since-charge/SinceChargePage.js';
import { TadPage } from '../tad/TadPage.js';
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
    const current = { ...search, end, days };
    if (
      search.end !== end ||
      search.days !== days ||
      Object.keys(location.search).length !== Object.keys(current).length
    ) {
      redirect({ to: '/', search: current, replace: true, throw: true });
    }
    return { current, today };
  },
  component: Overview,
});

function Overview() {
  const { current, today } = indexRoute.useRouteContext();
  if (current.view === 'tad') return <TadPage current={current} today={today} />;
  if (current.view === 'charges')
    return <ChargesPage key={current.end + String(current.days)} current={current} today={today} />;
  if (current.view === 'energy') return <SinceChargePage current={current} today={today} />;
  return <OverviewPage current={current} today={today} />;
}
