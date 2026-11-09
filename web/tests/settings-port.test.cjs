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
  useDebounced: (v) => v,
  identity: (v) => JSON.stringify([v.source, v.address]),
}));
const api = require("../src/api");
const Configure = require("../src/pages/Configure").default;
const Setup = require("../src/pages/Setup").default;
function render(element) {
  const view = mount(element);
  const browse = screen.queryByRole("button", {
    name: "View all retained data",
  });
  if (browse) fireEvent.click(browse);
  return view;
}
const field = (id, label, value) => ({
  id,
  label,
  help: "Owner supplied",
  required: true,
  max_bytes: 128,
  default: value,
  kind: { type: "text" },
});
const adapter = {
  id: "fixture-owner",
  label: "Fixture settings owner",
  description: "Fixture only",
  fields: [
    field("identity", "Fixed identity"),
    field("limit", "Owner limit", "10"),
  ],
  actions: [],
};
const editor = {
  adapter,
  draft: { adapter: adapter.id, values: { identity: "source-a", limit: "10" } },
  immutable: ["identity"],
  context: {
    summary: "Edit fixture settings",
    details: [
      ["Activation", "Restart the owning process; saving is not activation"],
    ],
  },
};
const workspace = {
  connections: [{ id: "source-a" }],
  adapters: [adapter],
  hasDraft: true,
  revision: 1,
  saved: true,
  total: 1,
  policy: {
    page_records: 10,
    selection_records: 10,
    poll_interval_ms: 1,
    debounce_ms: 1,
  },
  capabilities: {},
};
const row = {
  source: "source-a",
  address: "same-address",
  name: "Fixture signal",
  equipment: "Fixture equipment",
  collect: "off",
  mapping: "Suggested",
};
beforeEach(() => {
  api.request.mockReset();
  api.useResource.mockReturnValue({
    data: { records: [row], total: 1 },
    loading: false,
    error: "",
    reload: jest.fn(),
  });
});
test("new setup keeps optional declared defaults in advanced settings", () => {
  const declared = {
    ...adapter,
    fields: [
      field("identity", "Connection identity"),
      { ...field("optional", "Optional value", ""), required: false },
    ],
  };
  render(
    React.createElement(Setup, {
      workspace: { ...workspace, adapters: [declared] },
      close: jest.fn(),
      update: jest.fn(),
    }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: /Fixture settings owner/ }),
  );
  expect(
    screen.getByLabelText("Connection identity").closest("details"),
  ).toBeNull();
  expect(
    screen.getByLabelText("Optional value").closest("details"),
  ).not.toHaveAttribute("open");
});
afterEach(cleanup);
test("back from changed settings requires an explicit discard choice", () => {
  const close = jest.fn();
  render(
    React.createElement(Setup, { workspace, editor, close, update: jest.fn() }),
  );
  fireEvent.change(screen.getByLabelText("Owner limit"), {
    target: { value: "21" },
  });
  fireEvent.click(screen.getByRole("button", { name: "Back to Configure" }));
  expect(close).not.toHaveBeenCalled();
  expect(
    screen.getByRole("dialog", { name: "Unsaved settings edits" }),
  ).toBeVisible();
  fireEvent.click(
    screen.getByRole("button", { name: "Keep editing", exact: true }),
  );
  expect(screen.getByLabelText("Owner limit")).toHaveValue("21");
  fireEvent.click(screen.getByRole("button", { name: "Back to Configure" }));
  fireEvent.click(
    screen.getByRole("button", { name: "Discard these settings edits" }),
  );
  expect(close).toHaveBeenCalledTimes(1);
  expect(api.request).not.toHaveBeenCalled();
});

test("existing connection settings retain immutable identity and close without saving", async () => {
  api.request.mockImplementation(async (op) =>
    op === "setup_edit_connection" ? editor : { reset: true },
  );
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(
    screen.getByRole("button", { name: "source-a", hidden: true }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Connection settings", exact: true }),
  );
  expect(await screen.findByLabelText("Fixed identity")).toBeDisabled();
  expect(screen.getByLabelText("Owner limit")).toHaveValue("10");
  fireEvent.click(
    screen.getByRole("button", { name: "Back to Configure", exact: true }),
  );
  await waitFor(() => expect(api.request).toHaveBeenCalledWith("setup_begin"));
  expect(api.request.mock.calls.map((c) => c[0])).toEqual([
    "setup_edit_connection",
    "setup_begin",
  ]);
});

test("signal settings use exact source and address rather than its display name", async () => {
  api.request.mockResolvedValue(editor);
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(
    screen.getByRole("button", { name: "Fixture signal", exact: true }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Read settings", exact: true }),
  );
  await screen.findByRole("heading", {
    name: "Edit fixture settings",
    level: 1,
  });
  expect(api.request).toHaveBeenCalledWith("setup_edit_source", {
    source: "source-a",
    address: "same-address",
  });
});

test("declared component owner opens captured values and requires explicit reviewed confirmation", async () => {
  api.request.mockImplementation(async (op) => {
    if (op === "component_settings") return [adapter];
    if (op === "setup_edit_component") return editor;
    if (op === "setup_poll")
      return {
        pending: false,
        report: { summary: "Fixture test passed", details: [] },
      };
    if (op === "setup_review")
      return {
        digest: "exact-review",
        report: { summary: "Owner limit changes", details: [] },
      };
    if (op === "setup_confirm")
      return {
        message: "Settings saved; restart required",
        source: null,
        workspace,
      };
    return {};
  });
  render(React.createElement(Configure, { workspace, update: jest.fn() }));
  fireEvent.click(screen.getByText("Settings", { selector: "summary" }));
  fireEvent.click(
    screen.getByRole("button", { name: "Operational settings", exact: true }),
  );
  fireEvent.click(
    await screen.findByRole("button", { name: /Fixture settings owner/ }),
  );
  fireEvent.change(await screen.findByLabelText("Owner limit"), {
    target: { value: "17" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Test settings", exact: true }),
  );
  await screen.findByText("Fixture test passed");
  fireEvent.click(
    screen.getByRole("button", { name: "Review settings", exact: true }),
  );
  const confirm = await screen.findByRole("button", {
    name: "Confirm this action",
  });
  expect(confirm).toBeDisabled();
  fireEvent.click(
    screen.getByRole("checkbox", { name: /reviewed this exact action/ }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Keep editing", exact: true }),
  );
  fireEvent.change(screen.getByLabelText("Owner limit"), {
    target: { value: "18" },
  });
  expect(
    screen.queryByRole("button", { name: "Confirm this action" }),
  ).toBeNull();
  expect(api.request.mock.calls.some((c) => c[0] === "setup_confirm")).toBe(
    false,
  );
});

test("settings refusal keeps edited values and never claims activation", async () => {
  api.request.mockRejectedValue(
    new Error("Stale settings revision; review again"),
  );
  render(
    React.createElement(Setup, {
      workspace,
      editor,
      close: jest.fn(),
      update: jest.fn(),
    }),
  );
  fireEvent.change(screen.getByLabelText("Owner limit"), {
    target: { value: "19" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Review settings", exact: true }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Stale settings revision",
  );
  expect(screen.getByLabelText("Owner limit")).toHaveValue("19");
  expect(
    screen.getByText("Restart the owning process; saving is not activation"),
  ).toBeInTheDocument();
});
