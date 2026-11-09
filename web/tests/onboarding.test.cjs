const React = require("react");
const {
  render,
  screen,
  fireEvent,
  cleanup,
  waitFor,
} = require("@testing-library/react");
jest.mock("../src/api", () => ({
  request: jest.fn(),
  useResource: jest.fn(),
  useDebounced: (v) => v,
  identity: (v) => JSON.stringify([v.source, v.address]),
}));
const api = require("../src/api");
const Configure = require("../src/pages/Configure").default;
const AdapterPicker = require("../src/AdapterPicker").default;
const adapter = (id, label) => ({
  id,
  label,
  description: `Read values using ${label}`,
  actions: [],
  fields: [
    {
      id: "name",
      label: "Connection name",
      help: "Source identity",
      required: true,
      max_bytes: 128,
      kind: { type: "text" },
    },
  ],
});
const workspace = {
  connections: [],
  adapters: [
    adapter("independent-a", "Read driver A"),
    adapter("independent-b", "Read driver B"),
  ],
  hasDraft: false,
  saved: true,
  revision: 1,
  total: 0,
  capabilities: { companySchemaImport: false },
  policy: {
    page_records: 10,
    selection_records: 10,
    debounce_ms: 1,
    poll_interval_ms: 1,
  },
};
beforeEach(() => {
  api.request.mockReset();
  api.useResource.mockReturnValue({
    data: { records: [], total: 0 },
    loading: false,
    error: "",
    reload: jest.fn(),
  });
});
afterEach(cleanup);

test("first opening starts with searchable installed adapters, no empty catalogue or settings wall", () => {
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  expect(
    screen.getByRole("heading", { name: "Connect your first source" }),
  ).toBeVisible();
  expect(
    screen.queryByRole("heading", { name: "Signal catalogue" }),
  ).toBeNull();
  expect(
    screen.queryByRole("button", { name: "Operational settings" }),
  ).toBeNull();
  fireEvent.change(screen.getByLabelText("Search adapters"), {
    target: { value: "driver B" },
  });
  expect(
    screen.queryByRole("button", { name: "Connect with Read driver A" }),
  ).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Connect with Read driver B" }),
  );
  expect(screen.getByLabelText("Connection name")).toHaveFocus();
  fireEvent.change(screen.getByLabelText("Connection name"), {
    target: { value: "My source" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Choose another adapter" }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Connect with Read driver B" }),
  );
  expect(screen.getByLabelText("Connection name")).toHaveValue("My source");
  expect(api.request).not.toHaveBeenCalled();
});

test("local package import reviews exact code and requires explicit trust before installation", async () => {
  const package_ = {
    digest: "a".repeat(64),
    bytes: 12,
    manifest: {
      id: "test-package",
      version: "1.0",
      publisher: "Fixture",
      contract: "source-v1",
      protocols: ["fixture"],
      capabilities: ["read"],
      setup: adapter("test-package", "Test package"),
      entry: { kind: "runtime", runtime: "test-runtime", artifact: "test.jar" },
    },
  };
  api.request
    .mockResolvedValueOnce({
      package: package_,
      expected: "absent",
      review: "exact-review",
    })
    .mockResolvedValueOnce(package_);
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(
    screen.getByRole("button", { name: "Import package", exact: true }),
  );
  fireEvent.change(screen.getByLabelText("Package directory"), {
    target: { value: "C:\\disposable-package" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Review package" }));
  const install = await screen.findByRole("button", {
    name: "Install reviewed package",
  });
  expect(install).toBeDisabled();
  expect(screen.getByText(/not independently authenticated/)).toBeVisible();
  fireEvent.click(screen.getByRole("checkbox"));
  fireEvent.click(install);
  await waitFor(() =>
    expect(api.request).toHaveBeenCalledWith("package_install", {
      review: "exact-review",
      trustCode: true,
    }),
  );
  expect(await screen.findByText(/was registered/)).toBeVisible();
  expect(
    screen.queryByRole("button", { name: "Connect with Test package" }),
  ).toBeNull();
});

test("schema availability is explained without selecting a standard or offering a fake selector", () => {
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByText("Where do I choose my company schema?"));
  expect(
    screen.getByText(/Company-schema import and selection are not available/),
  ).toBeInTheDocument();
  expect(screen.queryByRole("combobox", { name: /schema/i })).toBeNull();
  expect(api.request).not.toHaveBeenCalled();
});

test("empty and no-match adapter lists have recovery; existing budget pages independent implementations", () => {
  const choose = jest.fn();
  const view = render(
    React.createElement(AdapterPicker, {
      adapters: workspace.adapters,
      choose,
      disabled: false,
      limit: 1,
    }),
  );
  expect(
    screen.getByRole("button", { name: "Connect with Read driver A" }),
  ).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Next adapters" }));
  fireEvent.click(
    screen.getByRole("button", { name: "Connect with Read driver B" }),
  );
  expect(choose).toHaveBeenCalledWith(workspace.adapters[1]);
  fireEvent.change(screen.getByLabelText("Search adapters"), {
    target: { value: "not-installed" },
  });
  expect(
    screen.getByRole("heading", { name: "No adapters match" }),
  ).toBeVisible();
  fireEvent.click(screen.getByRole("button", { name: "Clear search" }));
  view.rerender(
    React.createElement(AdapterPicker, {
      adapters: [],
      choose,
      disabled: false,
      limit: 1,
    }),
  );
  expect(
    screen.getByRole("heading", { name: "No installed adapters available" }),
  ).toBeVisible();
});

test("read-only and unavailable workspaces explain disabled connection actions", () => {
  render(
    React.createElement(Configure, {
      workspace: {
        ...workspace,
        readOnly: true,
        workspaceError: "Registry unavailable",
      },
      update: jest.fn(),
    }),
  );
  expect(
    screen.getByRole("button", { name: "Connect with Read driver A" }),
  ).toBeDisabled();
  expect(screen.getByText("Workspace needs attention")).toBeVisible();
  expect(screen.getByText("Connection changes are unavailable")).toBeVisible();
});

test("existing connections open on overview; explicit data navigation preserves selection and scope", () => {
  api.useResource.mockReturnValue({
    data: {
      records: [
        {
          source: "source-a",
          address: "tag-a",
          name: "Temperature",
          collect: "on",
          mapping: "Confirmed",
        },
      ],
      total: 1,
    },
    loading: false,
    error: "",
    reload: jest.fn(),
  });
  const value = {
    ...workspace,
    hasDraft: true,
    total: 1,
    connections: [
      { id: "source-a", description: "Existing connection" },
      { id: "source-b" },
    ],
  };
  const view = render(
    React.createElement(Configure, { workspace: value, update: jest.fn() }),
  );
  expect(
    screen.getByRole("heading", { name: "Connections", exact: true }),
  ).toBeVisible();
  expect(
    screen.queryByRole("heading", { name: "Signal catalogue" }),
  ).toBeNull();
  fireEvent.change(screen.getByLabelText("Search connections"), {
    target: { value: "source-a" },
  });
  expect(
    screen.queryByRole("button", { name: "Browse data from source-b" }),
  ).toBeNull();
  fireEvent.click(
    screen.getByRole("button", { name: "Browse data from source-a" }),
  );
  fireEvent.click(screen.getByLabelText("Select Temperature"));
  fireEvent.click(screen.getByRole("button", { name: "Back to connections" }));
  fireEvent.click(
    screen.getByRole("button", { name: "Browse data from source-a" }),
  );
  expect(screen.getByLabelText("Select Temperature")).toBeChecked();
  expect(api.useResource).toHaveBeenCalledWith(
    "catalogue",
    expect.objectContaining({ source: "source-a" }),
  );
  expect(api.request).not.toHaveBeenCalled();
  expect(view.container.querySelector("[style]")).toBeNull();
});
