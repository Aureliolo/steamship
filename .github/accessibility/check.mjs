//   node check.mjs <site folder>    with CHROME set to the browser to drive

import { readdir, readFile } from "node:fs/promises";
import { createRequire } from "node:module";
import { join, resolve } from "node:path";
import { pathToFileURL } from "node:url";

import puppeteer from "puppeteer-core";

const RULES = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22a", "wcag22aa", "best-practice"];

const site = resolve(process.argv[2] ?? "target/site");
const pages = (await readdir(site)).filter((name) => name.endsWith(".html")).sort();
if (pages.length === 0) {
  console.error(`no pages in ${site}: build the site first`);
  process.exit(1);
}
const axe = await readFile(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

// A fresh runner's first Chrome start has outlasted puppeteer's default 30 seconds, and a launch
// that times out says nothing else about why.
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME,
  headless: true,
  dumpio: true,
  timeout: 120_000,
});
let violations = 0;
try {
  for (const scheme of ["light", "dark"]) {
    for (const name of pages) {
      const page = await browser.newPage();
      await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
      await page.goto(pathToFileURL(join(site, name)).href, { waitUntil: "load" });
      await page.addScriptTag({ content: axe });
      const found = await page.evaluate(
        (rules) => window.axe.run(document, { runOnly: { type: "tag", values: rules } }),
        RULES,
      );
      for (const violation of found.violations) {
        violations += 1;
        console.log(`${name}, ${scheme}: ${violation.id}: ${violation.help}`);
        for (const node of violation.nodes) {
          console.log(`  ${node.target.join(" ")}: ${node.failureSummary.replaceAll("\n", " ")}`);
        }
      }
      await page.close();
    }
  }
} finally {
  await browser.close();
}

if (violations > 0) {
  console.error(`${violations} accessibility rules broken; each is listed above with its elements`);
  process.exit(1);
}
console.log(`${pages.length} pages, light and dark: no accessibility rule broken`);
