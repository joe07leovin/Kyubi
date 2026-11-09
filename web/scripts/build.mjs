import { build } from "esbuild";
import * as sass from "sass";
import {
  mkdir,
  copyFile,
  writeFile,
  realpath,
  lstat,
  rm,
} from "node:fs/promises";
import { resolve, relative } from "node:path";
const project = await realpath(new URL("..", import.meta.url));
const output = resolve(project, "dist");
if (relative(project, output) !== "dist" || resolve("dist") !== output)
  throw new Error("Refusing a build outside this project dist directory");
const existing = await lstat(output).catch((error) => {
  if (error.code === "ENOENT") return null;
  throw error;
});
if (existing?.isSymbolicLink())
  throw new Error("Refusing to clear a linked output directory");
if (existing) {
  const actual = await realpath(output);
  if (actual !== output)
    throw new Error("Generated output resolved outside the expected target");
  await rm(output, { recursive: true });
}
await mkdir("dist/assets", { recursive: true });
const css = sass.compile("src/design/app.scss", {
  style: "compressed",
  sourceMap: false,
});
await writeFile("dist/assets/app.css", css.css);
await copyFile("index.html", "dist/index.html");
const result = await build({
  absWorkingDir: process.cwd(),
  entryPoints: { app: "./src/main.tsx" },
  outdir: "dist/assets",
  bundle: true,
  splitting: true,
  format: "esm",
  target: "es2022",
  minify: true,
  metafile: true,
  legalComments: "eof",
  chunkNames: "chunk-[hash]",
  define: { "process.env.NODE_ENV": '"production"' },
});
await writeFile("build-report.json", JSON.stringify(result.metafile, null, 2));
console.log("Built local assets; no external scripts, fonts or inline styles.");
