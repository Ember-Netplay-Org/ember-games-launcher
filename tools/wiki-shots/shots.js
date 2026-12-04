// Renders the launcher page (app/ui) with a mocked backend and writes one PNG per
// scene to docs/wiki/images. Usage: npm --prefix tools/wiki-shots run shots [id ...]
"use strict";

const fs = require("fs");
const path = require("path");
const { chromium } = require("playwright");
const installMock = require("./mock");
const scenes = require("./scenes");

const ROOT = path.resolve(__dirname, "../..");
const UI = path.join(ROOT, "app/ui");
const OUT = path.join(ROOT, "docs/wiki/images");
const FONTS = path.join(__dirname, "node_modules/@fontsource/inter/files");
const ORIGIN = "http://launcher.test";
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".png": "image/png", ".svg": "image/svg+xml", ".woff2": "font/woff2" };

// Inter is the page's first choice; bundling it keeps the shots the same on every machine.
const FONT_CSS = [400, 600, 700].map((w) =>
  `@font-face { font-family: Inter; font-weight: ${w}; src: url(/__fonts/inter-latin-${w}-normal.woff2) format("woff2"); }`).join("\n");

async function serve(route) {
  const url = new URL(route.request().url());
  const rel = decodeURIComponent(url.pathname);
  const file = rel.startsWith("/__fonts/") ? path.join(FONTS, path.basename(rel)) : path.join(UI, rel);
  if (!file.startsWith(UI) && !file.startsWith(FONTS)) return route.fulfill({ status: 403, body: "" });
  if (!fs.existsSync(file) || !fs.statSync(file).isFile()) return route.fulfill({ status: 404, body: "not found: " + rel });
  let body = fs.readFileSync(file);
  if (rel === "/style.css") body = Buffer.concat([Buffer.from(FONT_CSS + "\n"), body]);
  return route.fulfill({ status: 200, contentType: TYPES[path.extname(file)] || "application/octet-stream", body });
}

async function shoot(browser, scene) {
  const ctx = await browser.newContext({
    viewport: scene.viewport || { width: 1280, height: 800 }, deviceScaleFactor: 1,
    locale: "en-GB", timezoneId: "Europe/London", colorScheme: "dark",
  });
  const page = await ctx.newPage();
  const errors = [];
  page.on("console", (m) => { if (m.type() === "error") errors.push(m.text()); });
  page.on("pageerror", (e) => errors.push(e.message));
  await page.route(ORIGIN + "/**", serve);
  await page.addInitScript(installMock, scene.cfg);
  await page.goto(ORIGIN + "/index.html");
  // Started: overview read and every game's newest release answered.
  await page.waitForFunction(() => typeof ov !== "undefined" && ov && Object.keys(latest).length === ov.games.length);
  await page.keyboard.press("Shift");  // keyboard mode, so focused buttons show their ring
  for (const step of scene.steps) {
    await page.evaluate(step + "\nundefined;");  // never wait on what a step starts (an install hangs on purpose)
    await page.waitForTimeout(150);
  }
  await page.evaluate(() => document.fonts.ready);
  await page.waitForFunction(() => [...document.images].every((i) => i.complete));
  await page.waitForTimeout(400);  // progress bar transition
  if (errors.length) throw new Error(`${scene.id}: page errors:\n  ${errors.join("\n  ")}`);
  const file = path.join(OUT, scene.id + ".png");
  if (scene.shot === "dialog") {
    if (!(await page.isVisible("#scrim.on"))) throw new Error(scene.id + ": no dialog open");
    await page.locator("#dialog").screenshot({ path: file });
  } else {
    await page.screenshot({ path: file });
  }
  await ctx.close();
  return file;
}

(async () => {
  const only = process.argv.slice(2);
  const list = only.length ? scenes.filter((s) => only.includes(s.id)) : scenes;
  if (only.length && list.length !== only.length) throw new Error("unknown scene in: " + only.join(" "));
  fs.mkdirSync(OUT, { recursive: true });
  const browser = await chromium.launch();
  try {
    for (const s of list) console.log("wrote", path.relative(ROOT, await shoot(browser, s)));
  } finally {
    await browser.close();
  }
})().catch((e) => { console.error(e.message || e); process.exit(1); });
