import { createRoute } from '@tanstack/react-router';

import { validateBatterySearch } from '../battery/range.js';
import { VehiclePage } from '../vehicle/VehiclePage.js';
import { protectedRoute } from './protected.js';

export const vehicleRoute = createRoute({
  getParentRoute: () => protectedRoute,
  path: '/vehicle',
  validateSearch: validateBatterySearch,
  component: VehicleRoute,
});

function VehicleRoute() {
  const { range } = vehicleRoute.useSearch();
  return <VehiclePage range={range} />;
}
