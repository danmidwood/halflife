// Renders the PNG icons the manifest needs from the two SVGs beside them.
//
// Home screens don't take SVG: iOS ignores it entirely, and Android wants a
// maskable raster. So the SVGs in public/ are the source, and this writes
// the sizes out with the container's headless Chromium:
//
//   node scripts/icons.mjs
//
// Run it again after editing either SVG, and commit what it writes.

import { readFile, writeFile } from "node:fs/promises";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import puppeteer from "puppeteer-core";

const CHROMIUM = process.env.CHROMIUM ?? "/usr/bin/chromium";
const PUBLIC = join(dirname(fileURLToPath(import.meta.url)), "..", "public");

/** Which sizes come from which SVG. The maskable one keeps its drawing
 *  inside the middle 80%, because the launcher crops the rest away. */
const ICONS = [
  { from: "icon.svg", to: "icon-192.png", size: 192 },
  { from: "icon.svg", to: "icon-512.png", size: 512 },
  // iOS crops to its own rounded square and never a circle, so the plain
  // tile is the one it wants.
  { from: "icon.svg", to: "apple-touch-icon.png", size: 180 },
  { from: "icon-maskable.svg", to: "icon-maskable-512.png", size: 512 },
];

const browser = await puppeteer.launch({
  executablePath: CHROMIUM,
  args: ["--no-sandbox", "--disable-dev-shm-usage", "--force-color-profile=srgb"],
});

try {
  const page = await browser.newPage();
  for (const { from, to, size } of ICONS) {
    const svg = await readFile(join(PUBLIC, from), "utf8");
    await page.setViewport({ width: size, height: size, deviceScaleFactor: 1 });
    // A data URL, so nothing has to be served to render it.
    await page.goto(`data:text/html,${encodeURIComponent(`<style>
      html, body { margin: 0; background: transparent }
      svg { display: block; width: ${size}px; height: ${size}px }
    </style>${svg}`)}`);
    await writeFile(join(PUBLIC, to), await page.screenshot({ omitBackground: true }));
    console.log(`${to}  ${size}×${size}`);
  }
} finally {
  await browser.close();
}
