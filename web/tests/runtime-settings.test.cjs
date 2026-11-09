const React = require("react");
const {
  render,
  screen,
  fireEvent,
  waitFor,
  cleanup,
} = require("@testing-library/react");
jest.mock("../src/api", () => ({ request: jest.fn() }));
const api = require("../src/api");
const RuntimeSettings = require("../src/pages/RuntimeSettings").default;
afterEach(cleanup);
beforeEach(() => api.request.mockReset());
test("runtime values above JS safe integer range stay exact and require review", async () => {
  const old = "9007199254740993",
    next = "9007199254740995";
  let saved = false;
  api.request.mockImplementation(async (op) => {
    if (op === "setup_runtime_save") {
      saved = true;
      return { pending: true, job: "fixture-job" };
    }
    if (op === "setup_runtime_poll")
      return {
        pending: false,
        view: {
          revision: saved ? "next-revision" : "opening-revision",
          fields: [
            {
              name: "runtime.fixture_count",
              value: saved ? next : old,
              zeroAllowed: false,
            },
          ],
        },
      };
    return { pending: true, job: "fixture-job" };
  });
  const view = render(
    React.createElement(RuntimeSettings, {
      policy: { poll_interval_ms: 1 },
      close: jest.fn(),
    }),
  );
  await screen.findByLabelText("Runtime field");
  fireEvent.change(screen.getByLabelText("Runtime field"), {
    target: { value: "runtime.fixture_count" },
  });
  expect(screen.getByLabelText("Proposed value")).toHaveValue(old);
  fireEvent.change(screen.getByLabelText("Proposed value"), {
    target: { value: next },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Review runtime change", exact: true }),
  );
  expect(
    screen.getByRole("button", { name: "Save reviewed runtime setting" }),
  ).toBeDisabled();
  fireEvent.click(
    screen.getByRole("checkbox", { name: /reviewed this exact runtime/ }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Save reviewed runtime setting" }),
  );
  await waitFor(() =>
    expect(api.request).toHaveBeenCalledWith("setup_runtime_save", {
      expected: "opening-revision",
      name: "runtime.fixture_count",
      before: old,
      value: next,
      confirmed: true,
    }),
  );
  await screen.findByText("Runtime setting saved");
  expect(api.request).toHaveBeenCalledWith("setup_runtime_poll", {
    job: "fixture-job",
  });
  expect(screen.getByLabelText("Proposed value")).toHaveValue(next);
  expect(view.container.querySelector("[style]")).toBeNull();
});
test("runtime stale refusal preserves input and does not claim activation", async () => {
  api.request.mockImplementation(async (op) => {
    if (op === "setup_runtime_poll")
      return {
        pending: false,
        view: {
          revision: "opening",
          fields: [
            { name: "runtime.capacity", value: "10", zeroAllowed: false },
          ],
        },
      };
    if (op === "setup_runtime_save") throw new Error("Stale revision");
    return { pending: true, job: "fixture-job" };
  });
  render(
    React.createElement(RuntimeSettings, {
      policy: { poll_interval_ms: 1 },
      close: jest.fn(),
    }),
  );
  fireEvent.change(await screen.findByLabelText("Runtime field"), {
    target: { value: "runtime.capacity" },
  });
  fireEvent.change(screen.getByLabelText("Proposed value"), {
    target: { value: "11" },
  });
  fireEvent.click(
    screen.getByRole("button", { name: "Review runtime change", exact: true }),
  );
  fireEvent.click(
    screen.getByRole("checkbox", { name: /reviewed this exact runtime/ }),
  );
  fireEvent.click(
    screen.getByRole("button", { name: "Save reviewed runtime setting" }),
  );
  expect(await screen.findByRole("alert")).toHaveTextContent("Stale revision");
  expect(screen.getByLabelText("Proposed value")).toHaveValue("11");
  expect(screen.queryByText("Runtime setting saved")).toBeNull();
});
