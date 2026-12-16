import { queryOptions } from '@tanstack/react-query';
import { api, unwrap } from 'telemetry-web-api-client';

export const snapshotQuery = queryOptions({
  queryKey: ['snapshot'],
  queryFn: async ({ signal }) => unwrap(await api.getSnapshot({ signal })),
});
