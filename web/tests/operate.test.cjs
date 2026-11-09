const React = require("react");
const {
  render,
  screen,
  cleanup,
  act,
  within,
} = require("@testing-library/react");
jest.mock("../src/api", () => ({ useResource: jest.fn() }));
const api = require("../src/api");
const Operate = require("../src/pages/Operate").default;
afterEach(() => {
  cleanup();
  jest.useRealTimers();
});
test("a sampled Running snapshot ages to stale without inventing fresh rates", () => {
  jest.useFakeTimers();
  jest.setSystemTime(new Date("2026-11-09T03:00:00Z"));
  const data = {
    freshness: "Fresh",
    freshness_max_ms: 5000,
    sample_age_ms: 0,
    at_ms: Date.now(),
    phase: "running",
    raw_head: 42,
    sealed_values: 100,
    sealed_gaps: 0,
    append_failures: 0,
    values_rate: { per_second: 7, window_us: 1000000 },
    append_us: 10,
    decision: null,
    sources: [],
    faces: [],
    storage: null,
  };
  api.useResource.mockReturnValue({
    data,
    error: "",
    loading: false,
    reload: jest.fn(),
  });
  render(
    React.createElement(Operate, { policy: { refresh_interval_ms: 1000 } }),
  );
  expect(screen.getByText("Fresh sample")).toBeInTheDocument();
  const egress = screen
    .getByText("Egress · delivery backlog")
    .closest("section");
  expect(within(egress).getByText("Unavailable")).toBeInTheDocument();
  act(() => jest.advanceTimersByTime(6000));
  expect(screen.getByText("Stale sample")).toBeInTheDocument();
  const ingress = screen
    .getByText("Ingress · sealed readings/s")
    .closest("section");
  expect(within(ingress).getByText("Unavailable")).toBeInTheDocument();
  expect(within(ingress).queryByText("7")).toBeNull();
});
