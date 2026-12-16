import { useState, type KeyboardEvent, type PointerEvent } from 'react';

// Only one tab stop per chart. A tap or click holds the chosen point until dismissed.
export function useInspection(count: number) {
  const [pinned, pin] = useState<number | null>(null);
  const [hover, inspect] = useState<number | null>(null);
  const active = pinned ?? hover;
  function clear() {
    pin(null);
    inspect(null);
  }
  function drag(e: PointerEvent<HTMLDivElement>) {
    if (e.pointerType !== 'touch' || !count) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const i = Math.floor(((e.clientX - rect.left) * count) / rect.width);
    pin(Math.max(0, Math.min(count - 1, i)));
  }
  function item(i: number) {
    return {
      type: 'button' as const,
      tabIndex: i === (active ?? 0) ? 0 : -1,
      'aria-pressed': i === pinned,
      onClick: () => {
        if (pinned === i) clear();
        else pin(i);
      },
      onPointerMove: (e: PointerEvent<HTMLButtonElement>) => {
        if (e.pointerType !== 'touch') inspect(i);
      },
      onFocus: (e: React.FocusEvent<HTMLButtonElement>) => {
        if (e.target.matches(':focus-visible')) inspect(i);
      },
      onKeyDown: (e: KeyboardEvent<HTMLButtonElement>) => {
        const j =
          e.key === 'Home'
            ? 0
            : e.key === 'End'
              ? count - 1
              : e.key === 'ArrowRight'
                ? i + 1
                : e.key === 'ArrowLeft'
                  ? i - 1
                  : null;
        if (e.key === 'Escape') {
          clear();
          return;
        }
        if (j === null) return;
        e.preventDefault();
        const dest = Math.min(count - 1, Math.max(0, j));
        pin(null);
        inspect(dest);
        e.currentTarget.parentElement?.querySelectorAll('button')[dest]?.focus({ preventScroll: true });
      },
    };
  }
  return {
    active,
    pinned,
    clear,
    item,
    group: {
      onPointerMove: drag,
      onPointerLeave: () => {
        inspect(null);
      },
      onBlur: () => {
        inspect(null);
      },
    },
  };
}
