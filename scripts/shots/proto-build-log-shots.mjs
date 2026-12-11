// PROTOTYPE (proto/build-log): zh-TW shots of the three build-record designs. Run from scripts/shots
// in nix develop, with the demo + Vite pairs on 5181 (running) and 5182 (failed):
//   node proto-build-log-shots.mjs <out-dir>   (WIDTHS=390,1960 STATES=name:port,... VARIANTS=A,B,C)
import { chromium } from "@playwright/test"
const out = process.argv[2]
const states = (process.env.STATES ?? "running:5181,failed:5182")
  .split(",")
  .map((s) => s.split(":"))
const widths = (process.env.WIDTHS ?? "1440").split(",").map(Number)
const variants = (process.env.VARIANTS ?? "A,B,C").split(",")
const browser = await chromium.launch({ channel: "chromium" })
for (const width of widths) {
  const ctx = await browser.newContext({
    locale: "zh-TW",
    viewport: { width, height: 900 },
    deviceScaleFactor: Number(process.env.SCALE ?? 2),
  })
  const page = await ctx.newPage()
  for (const [state, port] of states) {
    for (const v of variants) {
      await page.goto(
        `http://localhost:${port}/projects/blog/services/Deployment/docs?tab=builds&variant=${v}`,
      )
      await page.getByText("紀錄", { exact: true }).first().waitFor({ timeout: 30000 })
      await page.waitForTimeout(1500)
      const h = await page.evaluate(() =>
        Math.max(...[...document.querySelectorAll("*")].map((e) => e.scrollHeight)),
      )
      await page.setViewportSize({ width, height: Math.min(h + 120, 5000) })
      await page.waitForTimeout(500)
      const name = `${v}-${state}${width === 1440 ? "" : "-" + width}.png`
      await page.screenshot({ path: `${out}/${name}`, fullPage: true })
      console.log(name)
      await page.setViewportSize({ width, height: 900 })
    }
  }
  await ctx.close()
}
await browser.close()
