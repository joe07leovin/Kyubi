const { transformSync } = require("esbuild");
module.exports = {
  process(source, path) {
    return {
      code: transformSync(source, {
        loader: path.endsWith(".tsx") ? "tsx" : "ts",
        format: "cjs",
        target: "es2022",
        jsx: "automatic",
        sourcemap: "inline",
        sourcefile: path,
      }).code,
    };
  },
};
