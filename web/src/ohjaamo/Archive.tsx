import './drives.css';
import { useSyncExternalStore } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate, useSearch } from '@tanstack/react-router';
import { archiveBounds, monthAt, useToday } from './data.js';
import { Glyph } from './Glyph.js';
import type { HistorySearch } from './search.js';

const months = [
  'Tammikuu',
  'Helmikuu',
  'Maaliskuu',
  'Huhtikuu',
  'Toukokuu',
  'Kesäkuu',
  'Heinäkuu',
  'Elokuu',
  'Syyskuu',
  'Lokakuu',
  'Marraskuu',
  'Joulukuu',
];
function observeScroll(update: () => void) {
  window.addEventListener('scroll', update, { passive: true });
  return () => {
    window.removeEventListener('scroll', update);
  };
}
export function usePinned(offset: number) {
  return useSyncExternalStore(observeScroll, () => window.scrollY > offset);
}

export function useArchive(path: '/parkissa' | '/ajot') {
  const client = useQueryClient();
  const search = useSearch({ strict: false });
  const navigate = useNavigate();
  const today = useToday();
  const bounds = archiveBounds(today, search);
  const { month } = bounds;
  const current = today.slice(0, 7);
  const options = Array.from({ length: 13 }, (_, i) => monthAt(current, -i));
  if (month && !options.includes(month)) options.push(month);
  function change(next: HistorySearch, resetScroll = true) {
    void navigate({ to: path, search: next, replace: true, resetScroll });
  }
  const pick = (key: string) => {
    change({ ...(search.lyhyet ? { lyhyet: true } : {}), ...(key ? { kuukausi: key } : {}) });
  };
  const more = () => {
    change({ sivu: (search.sivu ?? 1) + 1, ...(search.lyhyet ? { lyhyet: true } : {}) }, false);
  };
  const controls = (
    <div className="months">
      {month && (
        <button
          type="button"
          aria-label="Edellinen kuukausi"
          onClick={() => {
            pick(monthAt(month, -1));
          }}
        >
          <Glyph name="back" />
        </button>
      )}
      <span className="pick-month">
        <Glyph name="calendar" size={19} />
        <select
          aria-label="Ajanjakso"
          value={month ?? ''}
          onChange={(e) => {
            pick(e.currentTarget.value);
          }}
        >
          <option value="">{'Viimeiset ' + String(month ? 30 : bounds.days) + ' päivää'}</option>
          {options.map((key) => (
            <option key={key} value={key}>
              {months[Number(key.slice(5)) - 1]} {key.slice(0, 4)}
            </option>
          ))}
        </select>
        <Glyph name="down" size={16} />
      </span>
      {month && (
        <button
          type="button"
          aria-label="Seuraava kuukausi"
          disabled={month === current}
          onClick={() => {
            pick(monthAt(month, 1));
          }}
        >
          <Glyph name="next" />
        </button>
      )}
    </div>
  );
  return {
    today,
    controls,
    more,
    search,
    ...bounds,
    short: search.lyhyet === true,
    toggle: (lyhyet: boolean) => {
      client.setQueryData(['short-drives'], lyhyet);
      change({ ...search, lyhyet });
    },
  };
}
export function More({ click, stays = false }: { readonly click: () => void; readonly stays?: boolean }) {
  return (
    <div className="ride-more">
      <button type="button" onClick={click}>
        {stays ? 'Näytä vanhempia pysäköintejä' : 'Näytä vanhempia ajoja'}
        <Glyph name="down" size={18} />
      </button>
    </div>
  );
}
