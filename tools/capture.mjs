// ╔══════════════════════════════════════╗
// ║  Ryan Wetzstein                      ║
// ║  Surge                               ║
// ║  2026                                ║
// ╚══════════════════════════════════════╝

// Turns docs/capture.html (written by `surge --capture`) into docs/main.png.
// Needs Playwright: `npm i -g playwright` or NODE_PATH pointing at one.
//
//   surge serve --port 18080 --stall-every 6s --stall-for 1s &
//   surge http://127.0.0.1:18080/ -r 2000 -c 64 -d 20s --capture docs/capture.html
//   node tools/capture.mjs

import { createRequire } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";

// require() honors NODE_PATH; ESM imports don't.
const { chromium } = createRequire(import.meta.url)("playwright");

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
// Uses installed Edge or Chrome, so no browser download is needed.
const browser = await chromium.launch({ channel: process.env.SURGE_BROWSER ?? "msedge" });
const page = await browser.newPage({ deviceScaleFactor: 2 });
await page.goto(pathToFileURL(join(root, "docs", "capture.html")).href);
const pre = await page.$("pre");
await pre.screenshot({ path: join(root, "docs", "main.png") });
await browser.close();
console.log("wrote docs/main.png");
