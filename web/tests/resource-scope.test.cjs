const React = require("react");
const { render, screen, act, cleanup } = require("@testing-library/react");
const { useResource } = require("../src/api");

afterEach(() => {
  cleanup();
  delete global.fetch;
});

test("late catalogue response cannot replace a newly selected connection", async () => {
  const pending = [];
  global.fetch = jest.fn(
    (url, options) =>
      new Promise((resolve) => pending.push({ resolve, options })),
  );
  function View({ source }) {
    const result = useResource("catalogue", { source, offset: 0, revision: 1 });
    return React.createElement(
      "p",
      null,
      result.loading ? "Loading" : result.data?.source || "Empty",
    );
  }
  const view = render(React.createElement(View, { source: "source-a" }));
  view.rerender(React.createElement(View, { source: "source-b" }));
  expect(pending[0].options.signal.aborted).toBe(true);
  await act(async () =>
    pending[1].resolve({
      ok: true,
      json: async () => ({ data: { source: "source-b" } }),
    }),
  );
  expect(screen.getByText("source-b")).toBeInTheDocument();
  await act(async () =>
    pending[0].resolve({
      ok: true,
      json: async () => ({ data: { source: "source-a" } }),
    }),
  );
  expect(screen.getByText("source-b")).toBeInTheDocument();
  expect(screen.queryByText("source-a")).toBeNull();
});
