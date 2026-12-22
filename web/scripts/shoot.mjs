// Screenshots the app at phone size, from inside the dev container.
//
// There is no browser on the host side of this setup, so this is how a
// change to the page gets looked at. It drives the container's headless
// Chromium against a server that is already running and already has data;
// dev/README.md has the recipe for standing one up.
//
//   node scripts/shoot.mjs --url http://127.0.0.1:8080 --cookie <session> \
//     --out /tmp/shots [--scene main]
//
// Screenshots of real data are personal data: write them outside the
// repository and don't commit them.

import { mkdir } from "node:fs/promises";
import { join } from "node:path";

import puppeteer from "puppeteer-core";

const CHROMIUM = process.env.CHROMIUM ?? "/usr/bin/chromium";

// An iPhone 15-ish viewport: the size the design is drawn for.
const PHONE = { width: 393, height: 852, deviceScaleFactor: 2, isMobile: true, hasTouch: true };

/** Each scene is a state worth looking at, and how to get the page into
 *  it from a fresh load. */
const SCENES = {
  main: async () => {},

  amount: async (page) => {
    await tap(page, ".value");
  },

  effect: async (page) => {
    await tap(page, ".value");
    await tap(page, ".value");
  },

  // Held mid-drag rather than released: letting go springs the window
  // back to now, so a screenshot after that would show nothing new.
  ahead: async (page) => {
    const chart = await page.waitForSelector("canvas");
    const box = await chart.boundingBox();
    const middle = box.y + box.height / 2;
    await page.mouse.move(box.x + box.width - 20, middle);
    await page.mouse.down();
    await page.mouse.move(box.x + 30, middle, { steps: 12 });
    await new Promise((resolve) => setTimeout(resolve, 150));
  },

  sheet: async (page) => {
    await tap(page, ".opener");
    await page.waitForSelector(".sheet");
  },

  doses: async (page) => {
    await tap(page, '[aria-label="Recent doses"]');
    await page.waitForSelector(".row");
  },

  // A row opened for a correction, which is what the screen is for.
  correcting: async (page) => {
    await tap(page, '[aria-label="Recent doses"]');
    await tap(page, ".row");
  },

  settings: async (page) => {
    await tap(page, '[aria-label="Settings"]');
    await page.waitForSelector(".swatches");
  },

  // No connection: the kept snapshot, dimmed and dated, with a dose
  // logged into the queue in front of it. The failed requests in the
  // console are the point of the scene, not a fault in it. Last, because
  // the queued dose dies with the browser instead of reaching the demo.
  offline: async (page) => {
    await page.setOfflineMode(true);
    await tap(page, ".log .button");
  },
};

/** Screens longer than the phone, shot whole so nothing is cut off. */
const TALL = new Set(["doses", "correcting", "settings"]);

function arg(name, fallback) {
  const at = process.argv.indexOf(`--${name}`);
  return at === -1 ? fallback : process.argv[at + 1];
}

async function tap(page, selector) {
  await page.waitForSelector(selector);
  await page.click(selector);
  // Long enough for the animations in theme.css to settle.
  await new Promise((resolve) => setTimeout(resolve, 350));
}

const url = arg("url", "http://127.0.0.1:8080");
const out = arg("out", "/tmp/halflife-shots");
const cookie = arg("cookie");
const only = arg("scene");

await mkdir(out, { recursive: true });

const browser = await puppeteer.launch({
  executablePath: CHROMIUM,
  // The container has no user namespaces to sandbox into, and the only
  // page it ever opens is our own.
  args: ["--no-sandbox", "--disable-dev-shm-usage", "--force-color-profile=srgb"],
});

try {
  for (const [name, prepare] of Object.entries(SCENES)) {
    if (only && only !== name) continue;

    const page = await browser.newPage();
    await page.setViewport(PHONE);
    if (cookie) {
      const { hostname } = new URL(url);
      await browser.setCookie({ name: "halflife_session", value: cookie, domain: hostname, path: "/" });
    }

    const problems = [];
    page.on("console", (message) => message.type() === "error" && problems.push(message.text()));
    page.on("pageerror", (error) => problems.push(String(error)));

    await page.goto(url, { waitUntil: "networkidle0" });
    await prepare(page);

    const file = join(out, `${name}.png`);
    await page.screenshot({ path: file, fullPage: TALL.has(name) });
    console.log(`${file}${problems.length ? `  (${problems.length} console errors)` : ""}`);
    for (const problem of problems) console.log(`    ${problem}`);
    await page.close();
  }
} finally {
  await browser.close();
}
