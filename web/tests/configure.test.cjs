const React = require("react");
const {
  render: mount,
  screen,
  fireEvent,
  waitFor,
  cleanup,
} = require("@testing-library/react");
jest.mock("../src/api", () => ({
  request: jest.fn(),
  useResource: jest.fn(),
  useDebounced: (value) => value,
  identity: (value) => JSON.stringify([value.source, value.address]),
}));
const api = require("../src/api");
const Configure = require("../src/pages/Configure").default;
// Existing catalogue regressions enter through the new explicit overview action.
function render(element) {
  const view = mount(element);
  const browse = screen.queryByRole("button", {
    name: "View all retained data",
  });
  if (browse) fireEvent.click(browse);
  return view;
}
const rows = [
  {
    source: "plc-a",
    address: "tag-a",
    name: "Temperature",
    equipment: "Boiler A",
    collect: "off",
    mapping: "Suggested",
    site: "",
    area: "",
    unit: "",
    uom: "",
    class: "",
    measure: "",
    batch_role: "",
  },
  {
    source: "plc-b",
    address: "tag-b",
    name: "Pressure",
    equipment: "Boiler B",
    collect: "on",
    mapping: "Confirmed",
    site: "",
    area: "",
    unit: "",
    uom: "",
    class: "",
    measure: "",
    batch_role: "",
  },
];
const adapter = {
  id: "independent-test-adapter",
  label: "Test read adapter",
  description: "Fixture only",
  fields: [
    {
      id: "connection",
      label: "Connection name",
      required: true,
      max_bytes: 128,
      kind: { type: "text" },
      help: "Stable source identity",
    },
    {
      id: "location",
      label: "Endpoint",
      required: true,
      max_bytes: 256,
      kind: { type: "endpoint" },
      help: "Adapter-owned endpoint",
    },
  ],
  actions: [],
};
const workspace = {
  connections: [{ id: "plc-a" }, { id: "plc-b" }],
  adapters: [adapter],
  notice: "Retained fixture, not live readings",
  saved: true,
  revision: 2,
  hasDraft: true,
  total: 1000000,
  capabilities: {},
  policy: {
    page_records: 80,
    selection_records: 2000,
    debounce_ms: 250,
    poll_interval_ms: 1000,
    theme: "paper",
    density: "comfortable",
  },
};
beforeEach(() => {
  api.request.mockReset();
  api.useResource.mockReturnValue({
    data: { records: rows, total: 2, offset: 0, pageSize: 80, revision: 2 },
    error: "",
    loading: false,
    reload: jest.fn(),
  });
});
test("hidden meaning edits retain values and their original selection", async () => {
  api.request.mockResolvedValueOnce(workspace);
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByLabelText("Select Temperature"));
  fireEvent.click(screen.getByRole("button", { name: "Edit meaning" }));
  fireEvent.change(screen.getByLabelText("site"), {
    target: { value: "My site" },
  });
  fireEvent.change(screen.getByLabelText("area"), {
    target: { value: "My area" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Keep editing later" }));
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  fireEvent.click(screen.getByLabelText("Select Pressure"));
  fireEvent.click(screen.getByRole("button", { name: "Edit meaning" }));
  expect(screen.getByLabelText("site")).toHaveValue("My site");
  expect(screen.getByLabelText("area")).toHaveValue("My area");
  fireEvent.click(screen.getByRole("button", { name: "Update draft" }));
  await waitFor(() =>
    expect(api.request).toHaveBeenCalledWith("edit", {
      ids: [{ source: "plc-a", address: "tag-a" }],
      revision: 2,
      fields: { site: "My site", area: "My area" },
    }),
  );
});
afterEach(cleanup);

test("connection scope resets paging and retains explicit cross-source selections", () => {
  api.useResource.mockImplementation((operation, args) => ({
    data: {
      records: args.source
        ? rows.filter((r) => r.source === args.source)
        : rows,
      total: 200,
    },
    error: "",
    loading: false,
    reload: jest.fn(),
  }));
  render(
    React.createElement(Configure, {
      workspace: {
        ...workspace,
        connections: [{ id: "plc-a" }, { id: "plc-b" }],
      },
      update: jest.fn(),
    }),
  );
  expect(screen.getByRole("button", { name: "Discover data" })).toBeDisabled();
  expect(
    screen.getByText(/Choose one connection to enable discovery/),
  ).toBeVisible();
  fireEvent.click(screen.getByLabelText("Select Temperature"));
  fireEvent.click(screen.getByRole("button", { name: "Next" }));
  fireEvent.click(
    screen.getByRole("button", { name: "plc-b", exact: true, hidden: true }),
  );
  expect(api.useResource).toHaveBeenLastCalledWith(
    "catalogue",
    expect.objectContaining({ source: "plc-b", offset: 0 }),
  );
  expect(screen.queryByRole("button", { name: "Temperature" })).toBeNull();
  expect(
    screen.getByText(/1 outside this connection scope/),
  ).toBeInTheDocument();
  fireEvent.change(screen.getByLabelText("Search catalogue"), {
    target: { value: "Pressure" },
  });
  expect(api.useResource).toHaveBeenLastCalledWith(
    "catalogue",
    expect.objectContaining({ source: "plc-b", query: "Pressure" }),
  );
  fireEvent.click(
    screen.getByRole("button", {
      name: "All connections",
      exact: true,
      hidden: true,
    }),
  );
  expect(api.useResource).toHaveBeenLastCalledWith(
    "catalogue",
    expect.objectContaining({ source: "", offset: 0 }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  expect(screen.getByText("0 selected")).toBeInTheDocument();
  expect(api.request).not.toHaveBeenCalled();
});

test("editing blockers are expanded and actionable", () => {
  const view = render(
    React.createElement(Configure, {
      workspace: {
        ...workspace,
        readOnly: true,
        workspaceError: "Fixture workspace failed",
      },
      update: jest.fn(),
    }),
  );
  expect(
    screen.getByText(/Editing unavailable/).closest("details"),
  ).toHaveAttribute("open");
  expect(
    screen.getByText(/Workspace unavailable/).closest("details"),
  ).toHaveAttribute("open");
  expect(screen.getByRole("button", { name: "Save draft" })).toBeDisabled();
  expect(view.container.querySelector("[style]")).toBeNull();
});

test("saved connection retains its actual result and identity without automatic discovery", async () => {
  api.request
    .mockResolvedValueOnce({
      digest: "review-token",
      report: { summary: "Review fixture", details: [] },
    })
    .mockResolvedValueOnce({
      message: "Fixture saved; collector unchanged",
      source: "plc-b",
      workspace: { ...workspace, connections: [{ id: "plc-b" }] },
    });
  function Harness() {
    const [value, setValue] = React.useState(workspace);
    return React.createElement(Configure, {
      workspace: value,
      update: setValue,
    });
  }
  render(React.createElement(Harness));
  fireEvent.click(screen.getByRole("button", { name: "Add connection" }));
  fireEvent.click(screen.getByRole("button", { name: /Test read adapter/ }));
  fireEvent.click(screen.getByRole("button", { name: "Review connection" }));
  await screen.findByRole("checkbox", { name: /reviewed this exact action/ });
  fireEvent.click(
    screen.getByRole("checkbox", { name: /reviewed this exact action/ }),
  );
  fireEvent.click(screen.getByRole("button", { name: "Confirm this action" }));
  expect(
    await screen.findByText("Fixture saved; collector unchanged"),
  ).toBeVisible();
  expect(screen.getByText(/Next: discover data from plc-b/)).toBeVisible();
  expect(api.useResource).toHaveBeenLastCalledWith(
    "catalogue",
    expect.objectContaining({ source: "plc-b" }),
  );
  expect(api.request.mock.calls.map((c) => c[0])).toEqual([
    "setup_review",
    "setup_confirm",
  ]);
});

test("saved desired configuration is distinguished from runtime evidence", () => {
  const operate = jest.fn();
  render(
    React.createElement(Configure, { workspace, update: jest.fn(), operate }),
  );
  expect(
    screen.getByText(/runtime activation is not confirmed here/),
  ).toBeVisible();
  expect(screen.getByText(/Retained metadata is not live data/)).toBeVisible();
  fireEvent.click(
    screen.getByRole("button", { name: "Check runtime in Operate" }),
  );
  expect(operate).toHaveBeenCalledTimes(1);
});
test("explicit page selection can be cleared without changing collection", () => {
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByLabelText("Select this page"));
  expect(screen.getByText("2 selected")).toBeInTheDocument();
  fireEvent.click(screen.getByRole("button", { name: "Clear selection" }));
  expect(screen.getByText("0 selected")).toBeInTheDocument();
  expect(api.request).not.toHaveBeenCalled();
});
test("back from setup retains entered adapter values when reopened", () => {
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByRole("button", { name: "Add connection" }));
  fireEvent.click(screen.getByRole("button", { name: /Test read adapter/ }));
  fireEvent.change(screen.getByLabelText(/Connection name/), {
    target: { value: "My source" },
  });
  fireEvent.change(screen.getByLabelText(/Endpoint/), {
    target: { value: "https://fixture.invalid" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Back to Configure" }));
  fireEvent.click(screen.getByRole("button", { name: "Add connection" }));
  expect(screen.getByLabelText(/Connection name/)).toHaveValue("My source");
  expect(screen.getByLabelText(/Endpoint/)).toHaveValue(
    "https://fixture.invalid",
  );
});
test("failed connection test is actionable and preserves the form", async () => {
  api.request.mockRejectedValueOnce(
    new Error("Certificate requires source owner approval"),
  );
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByRole("button", { name: "Add connection" }));
  fireEvent.click(screen.getByRole("button", { name: /Test read adapter/ }));
  fireEvent.change(screen.getByLabelText(/Connection name/), {
    target: { value: "My source" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Test connection" }));
  await waitFor(() =>
    expect(screen.getByRole("alert")).toHaveTextContent(
      "source owner approval",
    ),
  );
  expect(screen.getByLabelText(/Connection name/)).toHaveValue("My source");
});
test("loading and empty results have honest states and no styling attributes", () => {
  api.useResource.mockReturnValue({
    data: undefined,
    error: "",
    loading: true,
    reload: jest.fn(),
  });
  const view = render(
    React.createElement(Configure, { workspace, update: jest.fn() }),
  );
  expect(screen.getByRole("status")).toHaveTextContent(
    "Searching indexed catalogue",
  );
  expect(view.container.querySelector("[style]")).toBeNull();
  view.unmount();
  api.useResource.mockReturnValue({
    data: { records: [], total: 0 },
    error: "",
    loading: false,
    reload: jest.fn(),
  });
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  expect(screen.getByText("No catalogue entries match")).toBeInTheDocument();
});
test("configuration apply remains disabled until explicit review confirmation", async () => {
  api.request.mockResolvedValueOnce({
    summary: "One collection selection changes",
    revision: 2,
  });
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByRole("button", { name: "Review changes" }));
  const apply = await screen.findByRole("button", {
    name: "Apply reviewed revision",
  });
  expect(apply).toBeDisabled();
  fireEvent.click(
    screen.getByRole("checkbox", { name: /reviewed this exact revision/ }),
  );
  expect(apply).toBeEnabled();
  expect(api.request).toHaveBeenCalledWith("review", { revision: 2 });
});
