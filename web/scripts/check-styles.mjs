import { readFile, readdir } from "node:fs/promises";
import rules from "./style-rules.cjs";
const failures = [];
async function walk(folder) {
  for (const entry of await readdir(folder, { withFileTypes: true })) {
    const path = `${folder}/${entry.name}`;
    if (entry.isDirectory()) {
      await walk(path);
      continue;
    }
    if (!/\.(tsx?|scss)$/.test(path)) continue;
    const text = await readFile(path, "utf8");
    const errors = path.endsWith(".scss")
      ? rules.checkScss(text, path)
      : rules.checkTypeScript(text, path);
    failures.push(...errors.map((error) => `${path}: ${error}`));
  }
}
await walk("src");
const html = await readFile("index.html", "utf8");
if (/\sstyle\s*=|<style\b|<script[^>]*>\s*[^<\s]/i.test(html))
  failures.push("index.html: inline CSS/script");
if (failures.length) {
  console.error(failures.join("\n"));
  process.exitCode = 1;
} else
  console.log(
    "PASS: source AST styling guard, central SCSS token guard, and external-only HTML assets.",
  );
