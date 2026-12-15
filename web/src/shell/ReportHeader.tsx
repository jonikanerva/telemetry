import { Link } from '@tanstack/react-router';
import type { RangeKey } from 'telemetry-web-api-client';

import { RangeSelector } from '../battery/RangeSelector.js';
import { fi } from '../i18n/fi.js';
import { Icon } from './Icon.js';

type ReportHeaderProps = {
  readonly page: 'battery' | 'consumption';
  readonly range: RangeKey;
  readonly status: string;
  readonly fetching: boolean;
  readonly refresh: () => void;
};

export function ReportHeader({ page, range, status, fetching, refresh }: ReportHeaderProps) {
  return (
    <div className="report-header">
      <div>
        <div className="report-title">
          <h1 id={`${page}-title`}>{page === 'battery' ? fi.batteryTitle : fi.consumptionTitle}</h1>
          {page === 'battery' ? (
            <Link className="vehicle-link" to="/vehicle" search={{ range }}>
              <Icon name="car" /> {fi.technical.title} <Icon name="next" />
            </Link>
          ) : null}
        </div>
        <p role="status" data-testid="fetched-at">
          {status}
        </p>
      </div>
      <div className="report-controls">
        <RangeSelector current={range} to={`/${page}`} />
        {/* Keep keyboard focus while the live region announces the result. */}
        <button
          type="button"
          className="refresh"
          aria-label={fi.refresh}
          aria-disabled={fetching || undefined}
          onClick={() => {
            if (!fetching) refresh();
          }}
        >
          <Icon name="refresh" />
          <span>{fi.refresh}</span>
        </button>
      </div>
    </div>
  );
}
