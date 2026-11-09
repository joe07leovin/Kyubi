const ts = require("typescript");
function checkTypeScript(text, path = "component.tsx") {
  const failures = [];
  const file = ts.createSourceFile(
    path,
    text,
    ts.ScriptTarget.Latest,
    true,
    path.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS,
  );
  const name = (node) =>
    ts.isIdentifier(node) || ts.isStringLiteral(node) ? node.text : undefined;
  const visit = (node) => {
    if (ts.isJsxAttribute(node) && name(node.name) === "style")
      failures.push("inline style prop");
    if (ts.isPropertyAssignment(node) && name(node.name) === "style")
      failures.push("inline style object");
    if (ts.isPropertyAccessExpression(node) && node.name.text === "style")
      failures.push("JS style access");
    if (
      ts.isElementAccessExpression(node) &&
      node.argumentExpression &&
      name(node.argumentExpression) === "style"
    )
      failures.push("computed style access");
    if (
      ts.isCallExpression(node) &&
      ts.isPropertyAccessExpression(node.expression) &&
      ["setAttribute", "createElement"].includes(node.expression.name.text) &&
      node.arguments.some(
        (argument) =>
          ts.isStringLiteral(argument) &&
          argument.text.toLowerCase() === "style",
      )
    )
      failures.push("runtime style injection");
    ts.forEachChild(node, visit);
  };
  visit(file);
  return failures;
}
function checkScss(text, path) {
  if (path.endsWith("_theme.scss")) return [];
  return /#[\da-f]{3,8}\b/i.test(text) ||
    /(?<![\w-])[-+]?(?:\d*\.)?\d+(?:px|rem|em|dvh|vh|ms|turn|%)(?![\w-])/.test(
      text,
    )
    ? ["styling literal outside central theme"]
    : [];
}
module.exports = { checkTypeScript, checkScss };
