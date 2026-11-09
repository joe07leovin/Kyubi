const React = require("react");
const {
  render,
  screen,
  fireEvent,
  cleanup,
} = require("@testing-library/react");
const Navigation = require("../src/Navigation").default;
afterEach(cleanup);
test("compact rail keeps all six names accessible and expands without changing route", () => {
  const navigate = jest.fn(),
    help = jest.fn();
  const view = render(
    React.createElement(Navigation, { route: "configure", navigate, help }),
  );
  const toggle = screen.getByRole("button", { name: "Expand navigation" });
  expect(toggle).toHaveAttribute("aria-expanded", "false");
  for (const name of [
    "Configure",
    "Operate",
    "Inspect",
    "Business",
    "Model",
    "Ontology",
  ]) {
    expect(screen.getByRole("button", { name, exact: true })).toHaveAttribute(
      "title",
      name,
    );
  }
  expect(
    screen.getByRole("button", { name: "Configure", exact: true }),
  ).toHaveAttribute("aria-current", "page");
  fireEvent.click(toggle);
  expect(
    screen.getByRole("button", { name: "Collapse navigation" }),
  ).toHaveAttribute("aria-expanded", "true");
  expect(navigate).not.toHaveBeenCalled();
  fireEvent.click(
    screen.getByRole("button", { name: "Business", exact: true }),
  );
  expect(navigate).toHaveBeenCalledWith("business");
  fireEvent.click(screen.getByRole("button", { name: "Keyboard and help" }));
  expect(help).toHaveBeenCalledTimes(1);
  expect(view.container.querySelector("[style]")).toBeNull();
});
