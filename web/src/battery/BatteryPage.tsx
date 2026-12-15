// The battery view "Akku" (VISION.md, view 1).
//
// The component renders one typed view state (view-state.ts). Each state
// of VISION.md has its own rendering and a `data-state` attribute:
// loading, unavailable, no data yet, data (with the gap, asleep, and
// stale branches), and stale usable data after a failed refresh.
import './battery.css';

import { useQuery } from '@tanstack/react-query';
import type { BatteryHistory, RangeKey } from 'telemetry-web-api-client';

import { fi } from '../i18n/fi.js';
import { ReportHeader } from '../shell/ReportHeader.js';
import { batteryQuery } from './battery-query.js';
import { DataBody, LoadingBody } from './BatteryBody.js';
import { refreshStatus, toBatteryViewState } from './view-state.js';
import type { FailureReason } from './view-state.js';

export function BatteryPage({ range }: { readonly range: RangeKey }) {
  const query = useQuery(batteryQuery(range));
  const state = toBatteryViewState({ status: query.status, error: query.error, data: query.data?.report });

  return (
    <section className="battery" aria-labelledby="battery-title" data-state={state.kind}>
      <ReportHeader
        page="battery"
        range={range}
        status={refreshStatus(state, query.isFetching)}
        fetching={query.isFetching}
        refresh={() => {
          void query.refetch();
        }}
      />
      {state.kind === 'loading' ? <LoadingBody /> : null}
      {state.kind === 'unavailable' || state.kind === 'stale_usable' ? (
        <FailureNotice
          reason={state.reason}
          title={state.kind === 'unavailable' ? fi.unavailableTitle : fi.staleUsableTitle}
        />
      ) : null}
      {query.data === undefined ? null : <ViewBody history={query.data} />}
    </section>
  );
}

function ViewBody({ history }: { readonly history: BatteryHistory }) {
  const view = history.report;
  if (view.state === 'no_data_yet') {
    return (
      <div className="notice notice-info" data-testid="no-data-yet">
        <p className="notice-title">{fi.noDataYetTitle}</p>
        <p>{fi.noDataYetBody}</p>
      </div>
    );
  }
  return <DataBody view={view} history={history} />;
}

// Not a live region: the status line above announces the outcome
// (refreshStatus), so the failure is announced once.
export function FailureNotice({ reason, title }: { readonly reason: FailureReason; readonly title: string }) {
  return (
    <div className="notice notice-error" data-testid="failure" data-reason={reason}>
      <p className="notice-title">{title}</p>
      <p>{fi.failures[reason]}</p>
      {reason === 'invalid_response' || reason === 'rejected_request' ? (
        <button
          type="button"
          onClick={() => {
            window.location.reload();
          }}
        >
          {fi.reloadButton}
        </button>
      ) : null}
    </div>
  );
}
