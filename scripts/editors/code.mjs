// VS Code with one file open, driven by its keys: node code.mjs FILE
// Reads {"do": ..., "text": ...} line by line and answers each with {"text": ...} or {"error": ...}.
import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "playwright-core";
import { downloadAndUnzipVSCode } from "@vscode/test-electron";

const mac = process.platform === "darwin";
const own = mkdtempSync(join(tmpdir(), "code-"));
mkdirSync(join(own, "user", "User"), { recursive: true });
// (nothing here changes how it opens, reads again or saves a file)
writeFileSync(
  join(own, "user", "User", "settings.json"),
  JSON.stringify({ "workbench.startupEditor": "none", "update.mode": "none", "telemetry.telemetryLevel": "off", "chat.disableAIFeatures": true }),
);
const port = 9300 + Math.floor(Math.random() * 600);
let child, browser, page, version;

async function start() {
  // (what it says goes to stderr: stdout is for the answers)
  const log = console.log;
  console.log = (...what) => console.error(...what);
  const exe = await downloadAndUnzipVSCode({ version: process.env.CODE_VERSION || "stable", cachePath: process.env.CODE_CACHE, reporter: { report() {}, error: console.error } });
  console.log = log;
  // (the folder it was put in is called after it)
  version = /vscode-[a-z0-9-]*?-(\d+\.\d+\.\d+)/.exec(exe)?.[1] ?? exe;
  child = spawn(
    exe,
    [
      `--remote-debugging-port=${port}`, "--no-sandbox", "--disable-gpu", "--skip-welcome", "--skip-release-notes", "--disable-updates",
      "--disable-workspace-trust", "--disable-extensions", "--use-inmemory-secretstorage",
      `--user-data-dir=${join(own, "user")}`, `--extensions-dir=${join(own, "extensions")}`, process.argv[2],
    ],
    { stdio: ["ignore", "ignore", "inherit"] },
  );
  const end = Date.now() + 90000;
  while (!page) {
    if (Date.now() > end) throw new Error("no window of VS Code to talk to");
    try {
      browser ??= await chromium.connectOverCDP(`http://127.0.0.1:${port}`);
      page = browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().includes("workbench"));
    } catch {}
    if (!page) await new Promise((done) => setTimeout(done, 500));
  }
  await page.waitForSelector(".monaco-editor .view-line", { timeout: 60000 });
}

const texts = (what) => page.locator(what).evaluateAll((all) => all.map((e) => e.innerText.replace(/\s+/g, " ").trim()).filter(Boolean).join(" / "));
const can = {
  wait: async () => version,
  screen: async () => (await page.locator(".monaco-editor .view-lines").first().innerText()).replaceAll("\u00a0", " "),
  question: async () => {
    const all = [await texts(".monaco-dialog-box"), await texts(".notifications-toasts .notification-list-item")].filter(Boolean).join(" / ");
    // (other notices have nothing to do with the file)
    return /save|overwrite|newer|changed on disk/i.test(all) ? all : "";
  },
  type: async (text) => {
    await page.locator(".monaco-editor .view-line").first().click();
    await page.keyboard.press(mac ? "Meta+ArrowUp" : "Control+Home");
    await page.keyboard.press(mac ? "Meta+ArrowRight" : "End");
    await page.keyboard.type(text, { delay: 40 });
    await page.keyboard.press("Escape");
    return "";
  },
  save: async () => (await page.keyboard.press(mac ? "Meta+s" : "Control+s"), ""),
  overwrite: async () => (await page.getByRole("button", { name: /overwrite/i }).first().click({ timeout: 5000 }), ""),
  dismiss: async () => (await page.keyboard.press("Escape"), ""),
  quit: async () => (child.kill("SIGKILL"), ""),
};

const answer = (what) => process.stdout.write(JSON.stringify(what) + "\n");
let ready = start();
ready.catch(() => {});
for await (const line of createInterface({ input: process.stdin })) {
  const { do: what, text } = JSON.parse(line);
  try {
    await ready;
    answer({ text: await can[what](text) });
  } catch (e) {
    answer({ error: String(e.message ?? e).slice(0, 500) });
  }
  if (what === "quit") break;
}
child?.kill("SIGKILL");
process.exit(0);
