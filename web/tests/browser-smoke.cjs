// Real bundled app and Rust ports. No simulated source success or device writes.
// Supply a browser-driver module and browser channel from the verification environment.
const { spawn } = require("node:child_process");
const fs = require("node:fs/promises");
const path = require("node:path");
const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const { parseArgs } = require("node:util");
const { values } = parseArgs({
  options: {
    binary: { type: "string" },
    config: { type: "string" },
    output: { type: "string" },
    state: { type: "string" },
    "exercise-draft": { type: "boolean", default: false },
    "ux-repair": { type: "boolean", default: false },
    protected: { type: "string", multiple: true, default: [] },
  },
});
if (
  !values.binary ||
  !values.config ||
  !values.output ||
  !process.env.KYUBI_BROWSER_DRIVER
)
  throw new Error(
    "Supply --binary, --config, --output and KYUBI_BROWSER_DRIVER",
  );
const { chromium } = require(process.env.KYUBI_BROWSER_DRIVER);
const proofs = new WeakMap();
async function launch(policy) {
  const arguments_ = ["--config", path.resolve(values.config)];
  if (values.state) arguments_.push("--state", path.resolve(values.state));
  arguments_.push("web", "--no-browser", "--policy", policy);
  const child = spawn(path.resolve(values.binary), arguments_, {
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  let buffer = "";
  let diagnostic = "";
  child.stderr.on("data", (chunk) => {
    diagnostic += chunk.toString();
  });
  const startup = new Promise((resolve, reject) => {
    const timeout = setTimeout(
      () =>
        reject(
          new Error("Local review server did not start within test budget"),
        ),
      30000,
    );
    child.once("error", reject);
    child.once("exit", (code) => {
      clearTimeout(timeout);
      reject(
        new Error(
          `Review server exited before startup (${code}); diagnostic withheld to avoid leaking submitted input`,
        ),
      );
    });
    child.stdout.on("data", (chunk) => {
      buffer += chunk.toString();
      const url = buffer.match(/Kyubi web: (http:\/\/127\.0\.0\.1:\d+)/);
      const code = buffer.match(/pairing code: ([a-f0-9]+)/);
      if (url && code) {
        clearTimeout(timeout);
        resolve({ child, url: url[1], code: code[1] });
        buffer = "";
      }
    });
  });
  try {
    return await startup;
  } catch (error) {
    child.kill();
    throw error;
  }
}
async function pair(browser, server) {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 1000 },
  });
  const failures = [];
  const remote = [];
  page.on("pageerror", (error) => failures.push(error.message));
  page.on("console", (message) => {
    if (message.type() === "error")
      failures.push(
        `${message.text()} (${new URL(message.location().url || server.url).pathname})`,
      );
  });
  page.on("request", (request) => {
    if (!request.url().startsWith(server.url)) remote.push(request.url());
  });
  await page.goto(server.url);
  await page.getByLabel("Pairing code").fill(server.code);
  const pairing = page.waitForResponse(
    (response) =>
      response.url() === `${server.url}/api/v1/session` &&
      response.request().method() === "POST",
  );
  await page.getByRole("button", { name: "Pair browser" }).click();
  proofs.set(page, (await (await pairing).json()).proof);
  await page
    .getByRole("heading", { name: /^(Connections|Connect your first source)$/ })
    .waitFor();
  const retained = page.getByRole("button", {
    name: "View all retained data",
    exact: true,
  });
  if (await retained.isVisible()) await retained.click();
  return { page, failures, remote };
}
async function call(page, url, operation, args = {}) {
  const response = await page.request.post(`${url}/api/v1/workspace`, {
    headers: {
      Origin: url,
      "X-Kyubi-Request": "local",
      "X-Kyubi-Proof": proofs.get(page),
    },
    data: { operation, arguments: args },
  });
  const result = await response.json();
  if (!response.ok())
    throw new Error(
      `Management operation ${operation} failed (${response.status()})`,
    );
  return result.data;
}
async function stop(server) {
  if (!server.child.killed) {
    const ended = new Promise((resolve) => server.child.once("exit", resolve));
    server.child.kill();
    await ended;
  }
}
(async () => {
  const protectedFiles = [
    path.resolve(values.config),
    ...values.protected.map((file) => path.resolve(file)),
  ];
  const hash = async (file) =>
    createHash("sha256")
      .update(await fs.readFile(file))
      .digest("hex");
  const originalHashes = await Promise.all(protectedFiles.map(hash));
  if (values["exercise-draft"]) {
    if (
      !values.state ||
      (await fs.readFile(
        path.join(path.resolve(values.state), ".kyubi-web-test-fixture"),
        "utf8",
      )) !== "disposable web test"
    )
      throw new Error(
        "Draft writes require an explicitly marked disposable state directory",
      );
  }
  const output = path.resolve(values.output);
  const marker = path.join(output, ".kyubi-web-browser-fixture");
  try {
    await fs.mkdir(output);
    await fs.writeFile(marker, "disposable browser test", { flag: "wx" });
  } catch (error) {
    if (
      error.code !== "EEXIST" ||
      (await fs.readFile(marker, "utf8").catch(() => null)) !==
        "disposable browser test"
    )
      throw new Error(
        "Browser output must be a new directory or a marked disposable fixture",
      );
  }
  const policyFile = path.join(output, "web.toml");
  await fs.copyFile(path.resolve("config/web.toml"), policyFile);
  const browser = await chromium.launch({
    headless: true,
    channel: process.env.KYUBI_BROWSER_CHANNEL || undefined,
  });
  let server;
  try {
    server = await launch(policyFile);
    const { page, failures, remote } = await pair(browser, server);
    const workspace = await call(page, server.url, "workspace");
    assert(
      workspace.hasDraft,
      "Expected a real retained catalogue for this rehearsal",
    );
    assert(workspace.total > 0);
    const catalogue = await call(page, server.url, "catalogue", {
      query: "",
      offset: 0,
      revision: workspace.revision,
    });
    assert(catalogue.records.length <= workspace.policy.page_records);
    assert.equal(catalogue.total, workspace.total);
    if (values["exercise-draft"]) {
      assert(
        !workspace.readOnly,
        "Disposable fixture must own its draft lease",
      );
      await page
        .locator(".tag-table tbody input[type=checkbox]")
        .first()
        .check();
      await page
        .getByRole("button", { name: "Enable collection", exact: true })
        .click();
      await page.getByText(/Unsaved draft/).waitFor();
      await page
        .getByRole("button", { name: "Save draft", exact: true })
        .click();
      await page.getByText(/Draft saved/).waitFor();
      const stale = await page.request.post(`${server.url}/api/v1/workspace`, {
        headers: {
          Origin: server.url,
          "X-Kyubi-Request": "local",
          "X-Kyubi-Proof": proofs.get(page),
        },
        data: {
          operation: "edit",
          arguments: { revision: workspace.revision, ids: [], collect: false },
        },
      });
      assert.equal(stale.status(), 422);
    }
    await page.getByLabel("Select this page").check();
    await page.getByRole("button", { name: "Clear selection" }).click();
    await page.getByText("0 selected", { exact: true }).waitFor();
    if (values["ux-repair"]) {
      assert(!/\bF[1-6]\b/.test(await page.locator("body").innerText()));
      await page.setViewportSize({ width: 1280, height: 720 });
      const first = await page
        .locator(".tag-table tbody tr")
        .first()
        .boundingBox();
      assert(
        first && first.y < 600,
        "Catalogue must be visible without scrolling past setup controls",
      );
      assert(
        await page.evaluate(
          () => document.documentElement.scrollHeight <= innerHeight,
        ),
        "Only the workspace should scroll",
      );
      await page.setViewportSize({ width: 1440, height: 900 });
      if (workspace.connections.some((c) => c.id === "demo-plc-2")) {
        const priorErrors = failures.length;
        await page.getByLabel("Connection", { exact: true }).click();
        await page
          .getByRole("button", { name: "demo-plc-2", exact: true })
          .click();
        await page
          .getByRole("button", { name: "Discover data", exact: true })
          .click();
        const alert = page.locator('details[role="alert"]:visible').first();
        await alert.waitFor();
        assert.equal(
          await alert.getAttribute("open"),
          null,
          "Connection error must start as a compact token",
        );
        await alert.locator("summary").first().click();
        assert(
          (await alert.innerText()).includes("Discovering data / demo-plc-2"),
        );
        assert(
          (await alert.textContent()).includes("55166"),
          "Expected the reported refused endpoint diagnostic",
        );
        // This step deliberately elicits an application refusal; retain checks for every other console error.
        assert(
          failures
            .slice(priorErrors)
            .every((message) => message.includes("422")),
        );
        failures.splice(priorErrors);
        await alert.locator("summary").first().click();
      }
    }
    await page.screenshot({
      path: path.join(output, "configure.png"),
      fullPage: true,
      caret: "initial",
    });
    await page
      .getByRole("button", { name: "Add connection", exact: true })
      .click();
    const adapter = workspace.adapters[0];
    assert(adapter, "Expected the registered native setup descriptor");
    await page.getByRole("button", { name: new RegExp(adapter.label) }).click();
    const input = page.locator(".wizard input").first();
    await input.fill("retained-review-draft");
    await page.getByRole("button", { name: "Back to Configure" }).click();
    await page
      .getByRole("button", { name: "Add connection", exact: true })
      .click();
    assert.equal(
      await page.locator(".wizard input").first().inputValue(),
      "retained-review-draft",
    );
    await page.screenshot({
      path: path.join(output, "setup.png"),
      fullPage: true,
      caret: "initial",
    });
    await page.getByRole("button", { name: "Back to Configure" }).click();
    for (const [name, title] of [
      ["Operate", "Runtime operations"],
      ["Inspect", "Original evidence"],
      ["Business", "Business resources"],
      ["Model", "Context model"],
      ["Ontology", "Meaning and relationships"],
    ]) {
      await page
        .getByRole("navigation", { name: "Workspaces" })
        .getByRole("button", { name: new RegExp("^" + name) })
        .click();
      await page.getByRole("heading", { name: title, exact: true }).waitFor();
      await page.waitForFunction(
        () => !document.querySelector("main .loading"),
      );
      if (values["ux-repair"] && name === "Business") {
        const table = page.locator("table:visible");
        await table.getByRole("cell", { name: /^cmms-a/ }).waitFor();
        await table.getByRole("cell", { name: /^crm-ab/ }).waitFor();
        await page.screenshot({
          path: path.join(output, "business-resources.png"),
          fullPage: true,
          caret: "initial",
        });
        await page.getByLabel("Business connection", { exact: true }).click();
        await page.getByRole("button", { name: "cmms-a", exact: true }).click();
        await page.waitForFunction(() => {
          const rows = [...document.querySelectorAll("main table")]
            .filter((t) => t.checkVisibility())
            .flatMap((t) => [...t.querySelectorAll("tbody tr")]);
          return rows.length === 1 && rows[0].textContent.includes("cmms-a");
        });
        await page
          .getByRole("button", { name: "Open details", exact: true })
          .click();
        await page
          .getByRole("dialog")
          .getByText("Open", { exact: true })
          .waitFor();
        await page.screenshot({
          path: path.join(output, "business-details.png"),
          fullPage: true,
          caret: "initial",
        });
        await page
          .getByRole("dialog")
          .getByRole("button", { name: "Close", exact: true })
          .click();
        await page.getByLabel("Business connection", { exact: true }).click();
        await page
          .getByRole("button", { name: "All connections", exact: true })
          .click();
        await page
          .getByRole("button", {
            name: "Requests / command history",
            exact: true,
          })
          .click();
        await page
          .locator("table:visible")
          .getByText("one-command", { exact: true })
          .first()
          .waitFor();
      }
      if (values["ux-repair"] && name === "Ontology") {
        await page
          .getByRole("group", { name: "Ontology relationship graph" })
          .waitFor();
        assert(
          (await page.locator(".graph-node").count()) <= 5,
          "Readable graph neighbourhood must be bounded",
        );
        assert(
          (await page.locator(".graph-edge").count()) > 0,
          "Graph must contain actual directed edges",
        );
        const graph = page.getByRole("group", {
          name: "Ontology relationship graph",
        });
        const viewBox = await graph.getAttribute("viewBox");
        await page
          .getByRole("button", { name: "Zoom in", exact: true })
          .click();
        assert.notEqual(await graph.getAttribute("viewBox"), viewBox);
        await page
          .getByRole("button", { name: "Fit graph", exact: true })
          .click();
        assert.equal(await graph.getAttribute("viewBox"), viewBox);
      }
      const inline = await page.locator("[style]").evaluateAll((nodes) =>
        nodes.map((node) => ({
          tag: node.tagName,
          classes: node.className,
          style: node.getAttribute("style"),
        })),
      );
      if (inline.length)
        await fs.writeFile(
          path.join(output, "inline-diagnostic.json"),
          JSON.stringify(inline, null, 2),
        );
      assert.equal(inline.length, 0);
      assert.equal(await page.locator("style").count(), 0);
      await page.screenshot({
        path: path.join(output, name.toLowerCase() + ".png"),
        fullPage: true,
        caret: "initial",
      });
    }
    await page
      .getByRole("navigation", { name: "Workspaces" })
      .getByRole("button", { name: /^Configure/ })
      .click();
    await page
      .getByText("Settings", { selector: "summary", exact: true })
      .click();
    await page.getByRole("button", { name: "Interface settings" }).click();
    await page.getByLabel("theme", { exact: true }).selectOption("ink");
    await page.getByLabel("density", { exact: true }).selectOption("compact");
    await page
      .getByRole("button", { name: "Review settings", exact: true })
      .click();
    await page.getByRole("button", { name: "Save reviewed settings" }).click();
    await page
      .locator('details[role="status"]')
      .filter({ hasText: "Desired web settings saved" })
      .locator("summary")
      .click();
    await page.getByText(/Desired web settings saved/).waitFor();
    assert.equal(await page.locator("[style]").count(), 0);
    assert.deepEqual(failures, []);
    assert.deepEqual(remote, []);
    await page.close();
    await stop(server);
    server = undefined;
    server = await launch(policyFile);
    const second = await pair(browser, server);
    const active = await call(second.page, server.url, "workspace");
    assert.equal(active.policy.theme, "ink");
    assert.equal(active.policy.density, "compact");
    assert.equal(
      await second.page.locator(".application").getAttribute("data-theme"),
      "ink",
    );
    await second.page.screenshot({
      path: path.join(output, "ink-theme.png"),
      fullPage: true,
      caret: "initial",
    });
    for (const width of [1440, 1024, 390]) {
      await second.page.setViewportSize({ width, height: 1000 });
      assert(
        await second.page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
        `Viewport overflow at ${width}`,
      );
    }
    assert.deepEqual(second.failures, []);
    assert.deepEqual(second.remote, []);
    assert.deepEqual(
      await Promise.all(protectedFiles.map(hash)),
      originalHashes,
      "Original configuration/draft changed during disposable rehearsal",
    );
    await fs.writeFile(
      path.join(output, "result.json"),
      JSON.stringify(
        {
          passed: true,
          catalogueEntries: workspace.total,
          readOnly: workspace.readOnly,
          disposableDraftSave: values["exercise-draft"],
          protectedFilesUnchanged: true,
          checks: [
            "real local pairing",
            "six workspace navigation",
            "bounded indexed catalogue",
            "clear selection",
            "setup back retains draft",
            "no inline styling or external requests",
            "reviewed settings and restart consumer",
            "responsive shell",
          ],
          unverified: [
            "device connection/trust grants",
            "configuration activation",
            "vendor actions/readback",
            "company schema import",
            "persistent evidence indexing",
          ],
        },
        null,
        2,
      ),
    );
    console.log(
      "PASS: real local browser workflow, six workspaces, indexed catalogue, retained setup draft, reviewed theme/restart, no inline styles or remote requests. No device writes or trust grants.",
    );
  } finally {
    if (server) await stop(server);
    await browser.close();
  }
})().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
