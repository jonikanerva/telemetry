import { createContext, useState, type ReactNode } from 'react';

// Only the hypothetical slider choice persists across page navigation.
export const Goal = createContext<readonly [number | null, (n: number) => void]>([null, () => undefined]);
export function GoalProvider({ children }: { readonly children: ReactNode }) {
  const selection = useState<number | null>(null);
  return <Goal.Provider value={selection}>{children}</Goal.Provider>;
}

export function stops(level: number) {
  const result = [level];
  for (let n = (Math.floor(level / 10) + 1) * 10; n <= 100; n += 10) result.push(n);
  return result;
}
export function selectedIndex(levels: readonly number[], goal: number | null) {
  const wanted = goal ?? 80;
  return Math.max(0, levels.indexOf(wanted));
}
