const symbols = {
  work: (
    <>
      <rect x="3" y="7" width="18" height="13" rx="3" />
      <path d="M8 7V5c0-1 .6-1.6 1.6-1.6h4.8c1 0 1.6.6 1.6 1.6v2M3 12c5 2 13 2 18 0m-9-.1v3.2" />
    </>
  ),
  watch: (
    <>
      <path d="M12 2.7 4.5 6v5.5c0 4 3.2 7.6 7.5 9.8 4.3-2.2 7.5-5.8 7.5-9.8V6L12 2.7Z" />
      <circle cx="12" cy="11.5" r="2.7" />
    </>
  ),
  defrost: (
    <>
      <path d="M3 8q9-4 18 0l-2 10H5ZM8.5 14l1-3m2.5 3v-4m3.5 4-1-3" />
    </>
  ),
  warm: (
    <>
      <path d="M7 3c-6 7 6 8 0 17M12 3c-6 7 6 8 0 17M17 3c-6 7 6 8 0 17" />
    </>
  ),
  calendar: (
    <>
      <rect x="3" y="5" width="18" height="16" rx="3" />
      <path d="M7.5 3v4m9-4v4M3 10h18M7 14h2m4 0h3m-9 3.5h2" />
    </>
  ),
  shrink: (
    <>
      <path d="M9 4v5H4m11-5v5h5M4 15h5v5m6 0v-5h5" />
    </>
  ),
  return: (
    <>
      <path d="M20 12H4m7-7-7 7 7 7" />
    </>
  ),
  air: (
    <>
      <path d="M3 7h10a2.5 2.5 0 1 0-2.5-2.5M3 12h15a2.8 2.8 0 1 0-2.8-2.8M3 17h9a2.5 2.5 0 1 1-2.5 2.5" />
    </>
  ),
  odometer: (
    <>
      <path d="M3 18a10 10 0 1 1 18 0H3Z M12 14l5-6 M5 13h1.7 M7 7.8l1 1.5M12 5v2m5.5 6H19" />
      <circle cx="12" cy="14" r="1" />
    </>
  ),
  mark: (
    <>
      <path d="M2 17 10 5h4L6 17zM10 17l6-9 6 9h-4l-2-3-2 3z" fill="currentColor" stroke="none" />
    </>
  ),
  car: (
    <>
      <path d="M4.6 9.2 6.4 5.6A2 2 0 0 1 8.3 4.5h7.4a2 2 0 0 1 1.9 1.1l1.8 3.6M3 9l2 .7h14l2-.7M4.8 9.8l-1.6 2.4a2 2 0 0 0-.3 1.2v4.3a1 1 0 0 0 1 1h2l.6-2h11l.6 2h2a1 1 0 0 0 1-1v-4.3a2 2 0 0 0-.3-1.2l-1.6-2.4M6.3 13.2l2 .3m7.4 0 2-.3" />
    </>
  ),
  route: (
    <>
      <circle cx="6" cy="5.6" r="2.6" />
      <circle cx="18" cy="18.4" r="2.6" />
      <path d="M8.8 5.6h8.4a3.2 3.2 0 0 1 0 6.4H6.8a3.2 3.2 0 0 0 0 6.4h8.4" />
    </>
  ),
  park: (
    <>
      <rect x="3.3" y="3.3" width="17.4" height="17.4" rx="4.3" />
      <path d="M10 17V7.5h3.1a2.8 2.8 0 1 1 0 5.6H10" />
    </>
  ),
  energy: (
    <>
      <path d="M4 20V4m0 16h16M8 16v-3m5 3V9m5 7V5" />
    </>
  ),
  charge: (
    <>
      <path d="m14 2-10 12h7l-1 8 10-12h-7z" />
    </>
  ),
  next: (
    <>
      <path d="m9 6 6 6-6 6" />
    </>
  ),
  back: (
    <>
      <path d="m15 6-6 6 6 6" />
    </>
  ),
  arrow: (
    <>
      <path d="M4 12h15m-6-6 6 6-6 6" />
    </>
  ),
  expand: (
    <>
      <path d="M9 4H4v5m11-5h5v5M9 20H4v-5m11 5h5v-5" />
    </>
  ),
  time: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 7v5l3 2" />
    </>
  ),
  home: (
    <>
      <path d="M3 11 12 3.5 21 11m-16-1v9a1 1 0 0 0 1 1h4v-6h4v6h4a1 1 0 0 0 1-1v-9" />
    </>
  ),
  locked: (
    <>
      <rect x="5" y="10" width="14" height="11" rx="3" />
      <path d="M8 10V7a4 4 0 0 1 8 0v3M12 14v3" />
    </>
  ),
  therm: (
    <>
      <path d="M9 14V5a3 3 0 1 1 6 0v9a5 5 0 1 1-6 0ZM12 10v6" />
      <circle cx="12" cy="17" r="1" />
    </>
  ),
  outside: (
    <>
      <path d="M12 2v20M3.3 7l17.4 10M3.3 17 20.7 7M9 4l3 2.5L15 4M9 20l3-2.5 3 2.5m-11.5-9 3.7-1.4L6.5 6m14 7-3.7 1.4.7 3.6m-14-5 3.7 1.4-.7 3.6m14-7-3.7-1.4.7-3.6" />
    </>
  ),
  battery: (
    <>
      <rect x="2" y="6" width="18" height="12" rx="3" />
      <path d="M22.2 10v4M5.7 9.6v4.8m3.3-4.8v4.8m3.3-4.8v4.8" />
    </>
  ),
  info: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M12 11v5m0-9v.3" />
    </>
  ),
  wheel: (
    <>
      <circle cx="12" cy="12" r="9" />
      <circle cx="12" cy="12" r="2" />
      <path d="m3.5 10 6.5 1.5m4 0 6.5-1.5M12 14v7" />
    </>
  ),
  pin: (
    <>
      <path d="M19 10c0 5-7 11-7 11S5 15 5 10a7 7 0 1 1 14 0Z" />
      <circle cx="12" cy="10" r="2.2" />
    </>
  ),
  close: (
    <>
      <path d="m6 6 12 12M6 18 18 6" />
    </>
  ),
  batteryFull: (
    <>
      <rect x="1" y="6" width="19" height="12" rx="3" />
      <path d="M22.4 10.5v3" />
      <rect x="3.3" y="8.3" width="9.5" height="7.4" fill="currentColor" stroke="none" rx="1" />
    </>
  ),
  down: (
    <>
      <path d="m6 9 6 6 6-6" />
    </>
  ),
};
export type SymbolName = keyof typeof symbols;
export function Glyph({
  name,
  size = 20,
  className = '',
}: {
  readonly name: SymbolName;
  readonly size?: number;
  readonly className?: string;
}) {
  return (
    <svg
      aria-hidden="true"
      focusable="false"
      className={'ico ' + className}
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.75"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      {symbols[name]}
    </svg>
  );
}
