const { checkTypeScript, checkScss } = require("../scripts/style-rules.cjs");
test("the guard rejects common inline-style paths rather than only checking clean source", () => {
  for (const source of [
    'const x=<div style={{color:"red"}}/>',
    'element.style.color="red"',
    'element["style"].color="red"',
    'element.setAttribute("style","color:red")',
    'document.createElement("style")',
    'const props={style:{color:"red"}}',
  ])
    expect(checkTypeScript(source)).not.toHaveLength(0);
  expect(
    checkTypeScript(
      'const x=<div className="source-row" data-state="selected"/>',
    ),
  ).toHaveLength(0);
  expect(
    checkScss(".row { padding: 12px; }", "component.scss"),
  ).not.toHaveLength(0);
  expect(
    checkScss(
      ".row { padding:v(space-4); color:var(--foreground); }",
      "component.scss",
    ),
  ).toHaveLength(0);
  expect(checkScss("$space:12px;", "_theme.scss")).toHaveLength(0);
});
