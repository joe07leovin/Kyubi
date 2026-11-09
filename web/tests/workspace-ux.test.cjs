const React = require("react");
const {
  render,
  screen,
  fireEvent,
  cleanup,
  act,
} = require("@testing-library/react");
jest.mock("../src/api", () => ({
  useResource: jest.fn(),
  useDebounced: (v) => v,
}));
const api = require("../src/api");
const { Message } = require("../src/components");
const Picker = require("../src/ConnectionPicker").default;
const Evidence = require("../src/pages/Evidence").default;
const Ontology = require("../src/pages/Ontology").default;
const policy = {
  page_records: 12,
  selection_records: 100,
  poll_interval_ms: 1000,
  debounce_ms: 100,
};
beforeEach(() => api.useResource.mockReset());
afterEach(() => {
  cleanup();
  jest.useRealTimers();
});
test("long errors remain in an explicit compact disclosure", () => {
  render(
    React.createElement(
      Message,
      { error: true },
      "Full original certificate / connection cause retained",
    ),
  );
  const alert = screen.getByRole("alert");
  expect(alert.tagName).toBe("DETAILS");
  expect(alert).not.toHaveAttribute("open");
  expect(screen.getByLabelText("Failed actions")).toHaveTextContent("1");
  expect(alert).toHaveTextContent("Full original certificate");
  fireEvent.click(screen.getByText("Action needs attention")); // native disclosure is browser-tested
  expect(alert.querySelector("svg")).not.toBeNull();
  expect(alert.querySelector("[style]")).toBeNull();
});
test("many connections use a bounded selector and preserve exact identity", () => {
  const change = jest.fn();
  render(
    React.createElement(Picker, {
      label: "Connection",
      value: "",
      change,
      items: Array.from({ length: 400 }, (_, i) => `connection-${i}`),
      limit: 12,
    }),
  );
  expect(screen.getAllByRole("button", { hidden: true })).toHaveLength(13);
  fireEvent.change(screen.getByLabelText("Find connection"), {
    target: { value: "connection-399" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "connection-399", hidden: true }),
  );
  expect(change).toHaveBeenCalledWith("connection-399");
});
test("business connection changes send exact server filters and reset the cursor", () => {
  api.useResource.mockReturnValue({
    data: {
      records: [],
      sources: ["plant-a", "plant-ab"],
      entities: [],
      statuses: [],
      head: 20,
      through: 20,
      more: false,
    },
    error: "",
    loading: false,
    reload: jest.fn(),
  });
  render(React.createElement(Evidence, { policy, business: true }));
  fireEvent.click(
    screen.getByRole("button", { name: "plant-a", exact: true, hidden: true }),
  );
  expect(api.useResource).toHaveBeenLastCalledWith(
    "business",
    expect.objectContaining({ source: "plant-a", after: null, chain: "raw" }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Requests / command history" }),
  );
  expect(api.useResource).toHaveBeenLastCalledWith(
    "business",
    expect.objectContaining({ source: "plant-a", after: null, chain: "write" }),
  );
});
test("sparse business history advances bounded windows and can pause", () => {
  jest.useFakeTimers();
  api.useResource.mockReturnValue({
    data: {
      records: [],
      sources: [],
      entities: [],
      statuses: [],
      head: 100,
      through: 10,
      more: true,
    },
    error: "",
    loading: false,
    reload: jest.fn(),
  });
  render(React.createElement(Evidence, { policy, business: true }));
  act(() => jest.advanceTimersByTime(1000));
  expect(api.useResource).toHaveBeenLastCalledWith(
    "business",
    expect.objectContaining({ after: 10 }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Pause search" }));
  expect(screen.getByText("Search paused")).toBeInTheDocument();
});
test("ontology is an SVG relationship graph with explicit directed labels and node navigation", () => {
  const nodes = [
    {
      id: "class/tank",
      label: "Tank",
      kind: "class",
      description: "Defined tank",
    },
    {
      id: "measure/level",
      label: "Level",
      kind: "measure",
      description: "Defined level",
    },
  ];
  api.useResource.mockReturnValue({
    data: {
      nodes,
      edges: [
        {
          source: nodes[0].id,
          target: nodes[1].id,
          relation: "requires",
          origin: "Tank",
        },
        {
          source: nodes[0].id,
          target: nodes[1].id,
          relation: "allows",
          origin: "Vessel",
        },
      ],
      matches: nodes,
      focus: nodes[0].id,
      provenance: "Company ontology v1",
      total: 2,
    },
    error: "",
    loading: false,
    reload: jest.fn(),
  });
  const { container } = render(React.createElement(Ontology, { policy }));
  expect(
    screen.getByRole("group", { name: "Ontology relationship graph" }),
  ).toBeInTheDocument();
  expect(container.querySelector("path[marker-end]")).not.toBeNull();
  expect(container.querySelectorAll(".graph-edge")).toHaveLength(1);
  expect(container.querySelector(".graph-label")).toHaveTextContent(
    "requires / allows",
  );
  fireEvent.keyDown(screen.getByRole("button", { name: "Explore Level" }), {
    key: "Enter",
  });
  expect(api.useResource).toHaveBeenLastCalledWith("ontology_graph", {
    query: "",
    focus: "measure/level",
  });
  expect(container.querySelector("[style]")).toBeNull();
});
