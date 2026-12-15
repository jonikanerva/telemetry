import { createRoute } from '@tanstack/react-router';
import { NextChargePage } from '../next-charge/NextChargePage.js';
import { protectedRoute } from './protected.js';

export const nextChargeRoute = createRoute({
  getParentRoute: () => protectedRoute,
  path: '/next-charge',
  component: NextChargePage,
});
