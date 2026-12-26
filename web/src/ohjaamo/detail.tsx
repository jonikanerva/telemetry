import { useLocation, useNavigate, useRouter, Link } from '@tanstack/react-router';
import { useQueryClient } from '@tanstack/react-query';
import type { ActivityItem, TadDrive } from 'telemetry-web-api-client';
import { useEffect, useLayoutEffect } from 'react';
import { Glyph } from './Glyph.js';

import type { Stay } from './stays.js';

declare module '@tanstack/react-router' {
  interface HistoryState {
    panel?: string;
  }
}

type Origin = 'Auto' | 'Ajot' | 'TAD' | 'Parkissa' | 'Energiankäyttö';
export type Selection = (
  { type: 'drive'; rows: readonly ActivityItem[]; tad: readonly TadDrive[] } | { type: 'stay'; rows: readonly Stay[] }
) & { index: number; origin: Origin };

// The browser may persist history.state. Only store a random reference there.
// The actual event and its neighbours disappear on logout or a hard reload.
export function useOpen() {
  const client = useQueryClient();
  const navigate = useNavigate();
  const locationKey = useLocation({ select: (l) => l.state.__TSR_key });
  // The list can mount after lazy loading. Restore focus only when its rows
  // are present and only in the history entry that opened this detail.
  useLayoutEffect(() => {
    const key = ['return', locationKey];

    const state = client.getQueryData<{ target: string; y: number }>(key);
    if (!state) return;
    const node = document.querySelector<HTMLButtonElement>('[data-return="' + state.target + '"]');
    if (node) {
      client.removeQueries({ queryKey: key, exact: true });
      node.focus({ preventScroll: true });
      window.scrollTo(0, state.y);
    }
  });
  return (selection: Selection, replace = false) => {
    if (!replace) {
      const target = selection.type + String(selection.index);
      client.setQueryData(['return', locationKey], { target, y: window.scrollY });
    }
    const key = crypto.randomUUID();
    client.setQueryData(['detail', key], selection);
    void navigate({ to: selection.type === 'drive' ? '/ajot/ajo' : '/parkissa/jakso', state: { panel: key }, replace });
  };
}
export function useDetail() {
  const ref = useLocation({ select: (l) => l.state.panel });
  const client = useQueryClient();
  return ref ? client.getQueryData<Selection>(['detail', ref]) : undefined;
}
export function LostSelection({ drive }: { readonly drive: boolean }) {
  return <Link to={drive ? '/ajot' : '/parkissa'}>{drive ? 'Ajot' : 'Parkissa'}</Link>;
}
export function DetailHeader({
  selection,
  title,
  subtitle,
}: {
  readonly selection: Selection;
  readonly title: string;
  readonly subtitle: string;
}) {
  const router = useRouter();
  const open = useOpen();
  const drive = selection.type === 'drive';
  const back = () => {
    router.history.back();
  };
  useEffect(() => {
    const leave = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !e.defaultPrevented && !document.querySelector('.route-expanded'))
        router.history.back();
    };
    window.addEventListener('keydown', leave);
    return () => {
      window.removeEventListener('keydown', leave);
    };
  }, [router]);
  return (
    <header className="drive-heading">
      <button type="button" className="detail-back" onClick={back}>
        <Glyph name="return" size={19} />
        {selection.origin}
      </button>
      <div>
        <h1>{title}</h1>
        <p>{subtitle}</p>
      </div>
      <div className="neighbors">
        {([-1, 1] as const).map((step) => {
          const index = selection.index + step;
          return (
            <button
              type="button"
              key={step}
              disabled={index < 0 || index >= selection.rows.length}
              aria-label={(step === -1 ? 'Uudempi' : 'Vanhempi') + (drive ? ' ajo' : ' pysäköinti')}
              onClick={() => {
                open({ ...selection, index }, true);
              }}
            >
              <Glyph name={step === -1 ? 'back' : 'next'} />
            </button>
          );
        })}
      </div>
    </header>
  );
}
