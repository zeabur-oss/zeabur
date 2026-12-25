// Zeabur's README cover (sets.ts): the headline over a service's deployments, 1280×640.
// ZEABUR_SITE is a checkout of zeabur-oss/website after `bun ci`, for its fonts and logo.
import { join, resolve } from "node:path"
import { expect, test } from "./fixtures.ts"

const text = {
  en: ["Let AI deploy.", "No DevOps team required.", "Zeabur OSS, on your own servers"],
  "zh-TW": ["沒有 DevOps，", "也能放心讓 AI 部署", "Zeabur 開源版，裝在你自己的主機上"],
  "zh-CN": ["没有 DevOps，", "也能放心让 AI 部署", "Zeabur 开源版，装在你自己的服务器上"],
}
const logos = "public/brand/zeabur-brand-kit/01_Logos/SVG"
const seed = "src/fonts/line-seed/line-seed.css"
const misans = "node_modules/misans/lib/Normal/MiSans"

test.use({ viewport: { width: 900, height: 1000 } })

test("cover", async ({ page, shot }, info) => {
  const site = process.env.ZEABUR_SITE
  if (!site) throw new Error("ZEABUR_SITE is not set: a checkout of zeabur-oss/website")
  const [, locale, theme] = info.project.name.split("/") as [string, keyof typeof text, string]

  await page.goto("/projects/shop/services/Deployment/web?tab=deployments", {
    waitUntil: "networkidle",
  })
  const list = page.locator("section[aria-labelledby=deployments-title]")
  await expect(list).toBeVisible()
  await page.evaluate(() => document.fonts.ready)
  const image = (await list.screenshot({ animations: "disabled" })).toString("base64")

  const missing: string[] = []
  page.on("requestfailed", (request) => missing.push(request.url()))
  await page.route("http://cover.test/**", (route) => {
    const { pathname } = new URL(route.request().url())
    return pathname === "/"
      ? route.fulfill({ contentType: "text/html", body: html(locale, theme, image) })
      : route.fulfill({ path: join(resolve(site), pathname) })
  })
  await page.setViewportSize({ width: 1280, height: 640 })
  await page.goto("http://cover.test/", { waitUntil: "networkidle" })
  expect(missing).toEqual([])
  await shot({ fit: false })
})

function html(locale: keyof typeof text, theme: string, image: string): string {
  const [first, second, note] = text[locale]
  const dark = theme === "dark"
  const styles =
    locale === "zh-CN" ? [seed, `${misans}-Heavy.min.css`, `${misans}-Regular.min.css`] : [seed]
  const family = { en: '"LINE Seed"', "zh-TW": '"LINE Seed TW"', "zh-CN": '"LINE Seed", MiSans' }[
    locale
  ]
  return `<!doctype html>
<html lang="${locale}">
<meta charset="utf-8">
${styles.map((href) => `<link rel="stylesheet" href="/${href}">`).join("\n")}
<style>
  * { margin: 0; box-sizing: border-box; }
  body { position: relative; width: 1280px; height: 640px; padding: 52px 64px; overflow: hidden;
    font-family: ${family}, sans-serif;
    background: ${dark ? "#101012" : "#f4f4f5"}; color: ${dark ? "#f4f4f5" : "#101012"}; }
  header { display: flex; justify-content: space-between; height: 30px; }
  header p { font-size: 20px; line-height: 30px; color: ${dark ? "#a1a1aa" : "#5f5f68"}; }
  h1 { margin-top: 44px; font-size: ${locale === "en" ? 68 : 66}px; font-weight: 800; line-height: 1.14;
    letter-spacing: ${locale === "en" ? "-0.035em" : "0"}; }
  h1 span { display: block; color: ${dark ? "#a469ff" : "#6300ff"}; }
  .list { position: absolute; top: 326px; left: 64px; width: 1152px; border-radius: 16px;
    box-shadow: 0 0 0 1px ${dark ? "#2f2f35" : "#dcdce0"}; }
</style>
<header><img alt="" height="30" src="/${logos}/zeabur-logo-${theme}.svg"><p>${note}</p></header>
<h1>${first}<span>${second}</span></h1>
<img class="list" alt="" src="data:image/png;base64,${image}">
</html>`
}
