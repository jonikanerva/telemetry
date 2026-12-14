const paths = {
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
