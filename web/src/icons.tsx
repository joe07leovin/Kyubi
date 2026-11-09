// Fixed SVG artwork; all paint, stroke and dimensions inherit the central theme.
const paths = {
  sidebar: "M3 4h18v16H3zM9 4v16M5 8h2M5 12h2",
  adapter: "M8 3v5H3v5h5v8h5v-5h8V8h-8V3z",
  configure: "M4 7h16M4 17h16M8 4v6M16 14v6",
  operate: "M3 12h4l3-7 4 14 3-7h4",
  inspect: "m16 16 5 5M18 10a8 8 0 1 1-16 0 8 8 0 0 1 16 0",
  business: "M4 7h16v14H4zM8 7V3h8v4M4 12h16",
  model: "M3 4h7v7H3zM14 4h7v7h-7zM8 16h8v5H8zM6 11v3h12v-3M12 14v2",
  ontology:
    "M6 6h12M6 6l6 13 6-13M9 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0M21 6a3 3 0 1 1-6 0 3 3 0 0 1 6 0M15 19a3 3 0 1 1-6 0 3 3 0 0 1 6 0",
  alert: "m12 3 10 18H2zM12 8v6M12 17v1",
  info: "M12 10v7M12 6v1M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0",
  close: "m6 6 12 12M6 18 18 6",
  refresh:
    "M20 7v5h-5M4 17v-5h5M5 7a8 8 0 0 1 14-2l1 2M4 17l1 2a8 8 0 0 0 14-2",
  add: "M12 4v16M4 12h16",
  search: "m16 16 5 5M18 10a8 8 0 1 1-16 0 8 8 0 0 1 16 0",
  filter: "M3 5h18l-7 8v7l-4-2v-5z",
  fit: "M3 9V3h6M15 3h6v6M21 15v6h-6M9 21H3v-6",
  minus: "M4 12h16",
} as const;
export function Icon({ name }: { name: keyof typeof paths }) {
  return (
    <svg
      className="icon"
      viewBox="0 0 24 24"
      aria-hidden="true"
      focusable="false"
    >
      <path d={paths[name]} />
    </svg>
  );
}
