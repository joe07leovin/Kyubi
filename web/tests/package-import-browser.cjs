// Native local management + real filesystem store. Fixture bytes are never executable.
const { spawn } = require("node:child_process");
const fs = require("node:fs/promises");
const path = require("node:path");
const assert = require("node:assert/strict");
const { createHash } = require("node:crypto");
const { once } = require("node:events");
const { chromium } = require(process.env.KYUBI_BROWSER_DRIVER);
const binary = path.resolve(process.argv[2]);
const output = path.resolve(process.argv[3]);

async function launch(config) {
  const child = spawn(binary, ["--config", config, "web", "--no-browser"], {
    stdio: ["ignore", "pipe", "pipe"],
    windowsHide: true,
  });
  let text = "";
  const ready = await new Promise((resolve, reject) => {
    const timeout = setTimeout(
      () => reject(new Error("Disposable server startup timed out")),
      30000,
    );
    child.once("error", (error) => {
      clearTimeout(timeout);
      reject(error);
    });
    child.once("exit", () => {
      clearTimeout(timeout);
      reject(new Error("Disposable server exited before startup"));
    });
    child.stderr.resume();
    child.stdout.on("data", (chunk) => {
      text += chunk.toString();
      const url = text.match(/Kyubi web: (http:\/\/127\.0\.0\.1:\d+)/);
      const code = text.match(/pairing code: ([a-f0-9]+)/);
      if (url && code) {
        clearTimeout(timeout);
        resolve({ url: url[1], code: code[1] });
        text = "";
      }
    });
  }).catch((error) => {
    child.kill();
    throw error;
  });
  return { child, ...ready };
}
async function stop(server) {
  if (!server || server.child.exitCode !== null) return;
  const ended = once(server.child, "exit");
  server.child.kill(); // Only the fixture management process; no collector or writes run.
  await ended;
}
async function pair(browser, server) {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 960 },
  });
  await page.goto(server.url);
  await page.getByLabel("Pairing code").fill(server.code);
  const paired = page.waitForResponse(
    (r) =>
      r.url() === `${server.url}/api/v1/session` &&
      r.request().method() === "POST",
  );
  await page.getByRole("button", { name: "Pair browser" }).click();
  const proof = (await (await paired).json()).proof;
  await page
    .getByRole("heading", { name: /^(Installed adapters|Connections)$/ })
    .waitFor();
  return { page, proof };
}
async function call(page, server, proof, operation, arguments_ = {}) {
  const response = await page.request.post(`${server.url}/api/v1/workspace`, {
    headers: {
      Origin: server.url,
      "X-Kyubi-Request": "local",
      "X-Kyubi-Proof": proof,
    },
    data: { operation, arguments: arguments_ },
  });
  assert.equal(response.ok(), true, `Operation failed: ${operation}`);
  return (await response.json()).data;
}
(async () => {
  await fs.mkdir(output, { recursive: true });
  const root = await fs.mkdtemp(path.join(output, "fixture-"));
  const state = path.join(root, "state");
  const source = path.join(root, "package");
  await fs.mkdir(source);
  const artifact = Buffer.from(
    "Inert package fixture. Never execute this file.",
  );
  await fs.writeFile(path.join(source, "bridge.txt"), artifact);
  const digest = createHash("sha256").update(artifact).digest("hex");
  await fs.writeFile(
    path.join(source, "adapter.toml"),
    `format_version = 1
id = "review-fixture"
version = "1.0.0"
publisher = "Disposable fixture"
contract = "source-v1"
protocols = ["fixture"]
platforms = ["portable"]
resources = "signals"
capabilities = ["read"]
[setup]
id = "review-fixture"
label = "Review fixture"
description = "Inert package for import verification"
fields = [{id="endpoint", label="Endpoint", help="Fixture", required=true, max_bytes=256, kind={type="text"}}]
actions = []
[entry]
kind = "runtime"
runtime = "fixture-runtime"
artifact = "bridge.txt"
arguments = []
[[files]]
path = "bridge.txt"
sha256 = "${digest}"
bytes = ${artifact.length}
`,
  );
  const config = path.join(root, "channels.toml");
  await fs.writeFile(
    config,
    `[edge]\nid="package-ux"\nstate_dir='${state}'\nlog_dir='${path.join(root, "raw")}'\n`,
  );
  let server, browser;
  try {
    server = await launch(config);
    browser = await chromium.launch({
      channel: process.env.KYUBI_BROWSER_CHANNEL || "msedge",
      headless: true,
    });
    let { page, proof } = await pair(browser, server);
    const rail = page.getByRole("complementary", { name: "Kyubi navigation" });
    const collapsedWidth = (await rail.boundingBox()).width;
    await page.getByRole("button", { name: "Configure", exact: true }).focus();
    await page.keyboard.press("Tab");
    await page.keyboard.press("Shift+Tab");
    await page
      .getByRole("tooltip", { name: "Configure", exact: true })
      .waitFor();
    await page.screenshot({
      path: path.join(root, "navigation-collapsed.png"),
      caret: "initial",
    });
    await page
      .getByRole("button", { name: "Expand navigation", exact: true })
      .click();
    assert.ok((await rail.boundingBox()).width > collapsedWidth);
    await page.screenshot({
      path: path.join(root, "navigation-expanded.png"),
      caret: "initial",
    });
    await page
      .getByRole("button", { name: "Connect with OPC UA", exact: true })
      .click();
    const input = page
      .locator(".form-stack input:not([type=checkbox])")
      .first();
    await input.fill("navigation-draft");
    await page
      .getByRole("button", { name: "Collapse navigation", exact: true })
      .click();
    assert.equal((await rail.boundingBox()).width, collapsedWidth);
    await page.getByRole("button", { name: "Operate", exact: true }).click();
    await page.getByRole("button", { name: "Configure", exact: true }).click();
    assert.equal(await input.inputValue(), "navigation-draft");
    await page.screenshot({
      path: path.join(root, "connection-retained.png"),
      caret: "initial",
    });
    await page
      .getByRole("button", { name: "Choose another adapter", exact: true })
      .click();
    await page
      .getByRole("button", { name: "Import package", exact: true })
      .click();
    await page.getByLabel("Package directory").fill(source);
    await page.screenshot({
      path: path.join(root, "package-form.png"),
      caret: "initial",
    });
    assert.ok(
      (
        await page
          .getByRole("button", { name: "Review package", exact: true })
          .boundingBox()
      ).width <
        (await page.getByLabel("Package directory").boundingBox()).width,
    );
    await page
      .getByRole("button", { name: "Review package", exact: true })
      .click();
    const install = page.getByRole("button", {
      name: "Install reviewed package",
      exact: true,
    });
    await install.waitFor();
    assert.equal(await install.isDisabled(), true);
    assert.equal(
      (await call(page, server, proof, "package_list")).packages.length,
      0,
    );
    await page.getByRole("checkbox").check();
    await install.click();
    await page
      .getByText("Review fixture 1.0.0 was registered.", { exact: false })
      .waitFor();
    const registered = (await call(page, server, proof, "package_list"))
      .packages;
    assert.equal(registered.length, 1);
    assert.equal(registered[0].manifest.id, "review-fixture");
    assert.equal(
      await page
        .getByRole("button", { name: "Connect with Review fixture" })
        .count(),
      0,
    );
    for (const [width, height] of [
      [1440, 960],
      [1024, 900],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      await page.screenshot({
        path: path.join(root, `installed-${width}.png`),
        fullPage: true,
        caret: "initial",
      });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= window.innerWidth,
        ),
        true,
      );
    }
    assert.deepEqual(
      await page.locator("[style]").evaluateAll((elements) =>
        elements.map((element) => ({
          tag: element.tagName,
          css: element.getAttribute("style"),
        })),
      ),
      [],
    );
    await page.close();
    await stop(server);
    server = await launch(config);
    ({ page, proof } = await pair(browser, server));
    assert.equal(
      (await call(page, server, proof, "package_list")).packages[0].digest,
      registered[0].digest,
    );
    await page.close();
    await stop(server);
    const connectionsConfig = path.join(root, "connections.toml");
    await fs.writeFile(
      connectionsConfig,
      `[edge]\nid="density-connections"\nstate_dir='${path.join(root, "connections-state")}'\nlog_dir='${path.join(root, "connections-raw")}'\n` +
        ["machine-a", "machine-b"]
          .map(
            (id) =>
              `\n[[opcua.device]]\nid="${id}"\nendpoint="opc.tcp://127.0.0.1:9"\nsecurity={mode="none",acknowledge_insecure=true}\n`,
          )
          .join(""),
    );
    server = await launch(connectionsConfig);
    ({ page, proof } = await pair(browser, server));
    assert.equal(
      await page.locator(".connection-overview .browse-entry").count(),
      2,
    );
    await page.getByLabel("Search connections").fill("machine-a");
    assert.equal(
      await page.locator(".connection-overview .browse-entry").count(),
      1,
    );
    await page.getByLabel("Search connections").fill("");
    for (const [width, height] of [
      [1440, 960],
      [1024, 900],
      [390, 844],
    ]) {
      await page.setViewportSize({ width, height });
      await page.screenshot({
        path: path.join(root, `connections-${width}.png`),
        caret: "initial",
      });
      assert.equal(
        await page.evaluate(
          () => document.documentElement.scrollWidth <= innerWidth,
        ),
        true,
      );
    }
    assert.equal(await page.locator(".onboarding-item").count(), 0);
    await page.setViewportSize({ width: 1440, height: 960 });
    await page
      .locator(".onboarding-shell:visible")
      .screenshot({
        path: path.join(root, "connections-content.png"),
        caret: "initial",
      });
    await page
      .getByRole("button", { name: "Add connection", exact: true })
      .click();
    await page
      .getByRole("heading", { name: "Installed adapters", exact: true })
      .waitFor();
    await page
      .locator(".wizard.onboarding-shell:visible")
      .screenshot({
        path: path.join(root, "adapters-content.png"),
        caret: "initial",
      });
    await page
      .getByRole("button", { name: "Import package", exact: true })
      .click();
    await page.getByLabel("Package directory").waitFor();
    await page
      .locator(".wizard.onboarding-shell:visible")
      .screenshot({
        path: path.join(root, "package-content.png"),
        caret: "initial",
      });
    await fs.writeFile(
      path.join(root, "result.json"),
      JSON.stringify(
        {
          passed: true,
          package: registered[0].manifest.id,
          reopened: true,
          widths: [1440, 1024, 390],
          scope:
            "inert package import only; no source hosting or model acceptance",
        },
        null,
        2,
      ),
    );
    console.log(
      `PASS native package import, consent, registry readback, responsive widths and reopen: ${root}`,
    );
  } finally {
    if (browser) await browser.close();
    await stop(server);
  }
})().catch((error) => {
  console.error(error.stack);
  process.exitCode = 1;
});
