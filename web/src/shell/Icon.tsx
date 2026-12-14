const paths = {
  overview: 'M3 3h7v7H3z M14 3h7v7h-7z M3 14h7v7H3z M14 14h7v7h-7z',
  previous: 'm15 6-6 6 6 6',
  next: 'm9 6 6 6-6 6',
  charge: 'M14 2 4 14h7l-1 8 10-12h-7z',
  temperature: 'M9 14V5a3 3 0 0 1 6 0v9a5 5 0 1 1-6 0M12 9v8',
  car: 'M3 18v-6l2-7h14l2 7v7h-3v-2H6v2H3zM4 11h16M6 14h2m8 0h2',
  pulse: 'M2 14h5l4-11 5 18 3-10h4',
  battery: 'M2 7h17v10H2z M22 10v4 M5 10v4 M8 10v4 M11 10v4',
  consumption: 'M3 3v18h18M7 15l4-6 4 3 6-8',
  refresh: 'M21 5v6h-6 M21 11a9 9 0 1 0-2 7',
  logout: 'M10 4H4v16h6 M10 12h11m-5-5 5 5-5 5',
};

export function Icon({ name }: { readonly name: keyof typeof paths }) {
  return (
    <svg
      className="icon"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.8"
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
    >
      <path d={paths[name]} />
    </svg>
  );
}
