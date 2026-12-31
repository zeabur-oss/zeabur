// An apply that stops part way. The demo server makes the writes; the test only answers for the
// connection that failed after them.
import type { Page, Route } from "@playwright/test"

import type { Schemas } from "../../src/api/client"
import { change } from "../api"
import { en } from "../../src/i18n/en"
import { expect, test } from "../fixtures"

type Applied = { applied: Schemas.Applied[] }
type Apply = Schemas.ApplyRequest

const written = (
  { target }: { target: Schemas.PlanTarget },
  verb: string,
  applied?: Schemas.Applied,
) => ({
  verb,
  uid: applied?.uid,
  resourceVersion: applied?.resourceVersion,
  namespace: "shop",
  apiVersion: target.apiVersion,
  kind: target.kind,
  name: target.name,
})

/** Sends the first `sent` writes of the page's apply to the server. They can be of any change. */
async function send(page: Page, route: Route, sent: number) {
  const body = route.request().postDataJSON() as Apply
  if (sent === 0) return { body, applied: [] }
  const answer = await page.request.post("/api/v1/projects/shop/apply", {
    data: { changes: body.changes, writes: body.writes.slice(0, sent) },
    headers: { origin: new URL(page.url()).origin },
  })
  expect(answer.ok(), await answer.text()).toBe(true)
  return { body, applied: ((await answer.json()) as Applied).applied }
}

const refuse = (
  route: Route,
  status: number,
  kind: "already-exists" | "conflict" | "forbidden" | "unavailable",
  over: object,
) =>
  route.fulfill({
    status,
    contentType: "application/problem+json",
    json: {
      type: `/problems/${kind}`,
      title: "",
      status,
      detail: "",
      fix: en[`problem.fix.${kind}`],
      kind,
      summary: { key: `problem.summary.${kind}` },
      ...over,
    },
  })

const configMap = (name: string) =>
  `apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: ${name}\ndata: {a: b}\n`

const deployment = (name: string) => `apiVersion: apps/v1
kind: Deployment
metadata:
  name: ${name}
spec:
  selector: {matchLabels: {app: ${name}}}
  template:
    metadata: {labels: {app: ${name}}}
    spec: {containers: [{name: app, image: nginx}]}
`

async function create(
  page: Page,
  names: string[],
  words: { review: string; apply: string },
  documents = names.map(configMap),
) {
  await page.goto("/projects/shop/create/yaml")
  const editor = page.locator(".cm-content")
  await expect(editor).toContainText("kind: Deployment")
  await editor.click()
  await page.keyboard.press("ControlOrMeta+a")
  await page.keyboard.insertText(documents.join("---\n"))
  await page.getByRole("button", { name: words.review, exact: true }).click()
  await page.getByRole("dialog").getByRole("button", { name: words.apply, exact: true }).click()
}

const said = [
  {
    locale: "en-US",
    rest: "Apply the rest",
    review: "Review changes",
    apply: "Create 3 objects",
    kind: "Config file",
    done: "Created",
    uncertain: "May have been created",
    notSent: "Not started: Config file",
    others: "Skip and continue",
    exists: "is in the cluster now",
  },
  {
    locale: "zh-TW",
    rest: "套用剩下的變更",
    review: "檢查變更",
    apply: "建立 3 個物件",
    kind: "設定檔",
    done: "已建立",
    uncertain: "不確定是否已建立",
    notSent: "還沒開始：設定檔",
    others: "略過並繼續其他變更",
    exists: "已經在叢集裡",
  },
  {
    locale: "zh-CN",
    rest: "应用剩下的变更",
    review: "检查变更",
    apply: "创建 3 个对象",
    kind: "配置文件",
    done: "已创建",
    uncertain: "不确定是否已创建",
    notSent: "还没开始：配置文件",
    others: "跳过并继续其他变更",
    exists: "已经在集群里",
  },
]

for (const words of said) {
  test.describe(words.locale, () => {
    test.use({ locale: words.locale })

    test("a creation whose answer was lost is read again, and never sent again", async ({
      page,
    }) => {
      const names = ["a", "b", "c"].map((name) => `lost-${name}-${Date.now()}`)
      await page.route(
        "**/api/v1/projects/shop/apply",
        async (route) => {
          const { body, applied } = await send(page, route, 2)
          const [first, second] = body.writes.map((write, i) =>
            written(write, "create", applied[i]),
          )
          await refuse(route, 503, "unavailable", {
            applied: [first],
            unknown: { ...second, uid: undefined },
            failed: { step: 1, dryRun: false, object: second },
          })
        },
        { times: 1 },
      )
      await create(page, names, words)

      const stopped = page.getByRole("dialog")
      await expect(stopped).toContainText(`${words.kind} shop/${names[0]}${words.done}`)
      await expect(stopped).toContainText(`${words.kind} shop/${names[1]}${words.uncertain}`)
      await expect(stopped).toContainText(`${words.notSent} ${names[2]}`)
      await stopped.getByRole("button", { name: words.rest, exact: true }).click()

      // The server finds the object, and can't tell who created it.
      await expect(stopped).toContainText(words.exists)
      await expect(stopped).toContainText(`${words.notSent} ${names[2]}`)
      const finished = page.waitForResponse("**/api/v1/projects/shop/apply")
      await stopped.getByRole("button", { name: words.others }).click()
      const response = await finished
      expect(response.ok(), await response.text()).toBe(true)
      const { applied } = (await response.json()) as Applied
      expect(applied.map(({ target }) => target.name)).toEqual(names)
      await expect(stopped).toBeHidden()
      const maps = await page.request.get("/api/v1/projects/shop/configmaps")
      const { items } = (await maps.json()) as Schemas.ConfigMapList
      for (const name of names)
        expect(items.find((item) => item.origin.name === name)?.data).toEqual({ a: "b" })
    })
  })
}

test("a creation refused part way offers to delete only what it created", async ({ page }) => {
  const names = ["a", "b"].map((name) => `refused-${name}-${Date.now()}`)
  await page.route("**/api/v1/projects/shop/apply", async (route) => {
    const { body, applied } = await send(page, route, 1)
    const [first, second] = body.writes.map((write, i) => written(write, "create", applied[i]))
    await refuse(route, 403, "forbidden", {
      applied: [first],
      failed: { step: 1, dryRun: false, object: second },
    })
  })
  await create(page, names, { review: "Review changes", apply: "Create 2 objects" })

  const stopped = page.getByRole("dialog", { name: /^Not finished: / })
  await expect(stopped).toContainText(`Config file shop/${names[0]}Created`)
  await expect(stopped).toContainText(`Config file shop/${names[1]}Not created`)
  await stopped.getByRole("button", { name: "Delete the 1 just created" }).click()
  const cleanup = page.getByRole("dialog", { name: "Delete the object just created" })
  await expect(cleanup).toContainText(names[0] ?? "")
  await expect(cleanup).not.toContainText(names[1] ?? "")
})

test("a name that is taken by now is reviewed again without what is created", async ({ page }) => {
  const [web = "", first = "", taken = ""] = ["web", "a", "b"].map(
    (n) => `taken-${n}-${Date.now()}`,
  )
  await page.route(
    "**/api/v1/projects/shop/apply",
    async (route) => {
      const { body, applied } = await send(page, route, 1)
      const [done, failed] = body.writes.map((write, i) => written(write, "create", applied[i]))
      expect([done?.name, failed?.name]).toEqual([first, taken])
      await refuse(route, 409, "already-exists", {
        applied: [done],
        failed: { step: 1, dryRun: false, object: failed },
      })
    },
    { times: 1 },
  )
  // The Deployment is the first document, and it is created last.
  const documents = [deployment(web), configMap(first), configMap(taken)]
  const words = { review: "Review changes", apply: "Create 3 objects" }
  await create(page, [], words, documents)
  const stopped = page.getByRole("dialog", { name: /^Not finished: / })
  const planned = page.waitForRequest("**/api/v1/projects/shop/plan")
  await stopped.getByRole("button", { name: "Review again" }).click()
  const { changes } = (await planned).postDataJSON() as Schemas.ProjectPlanRequest
  const names = changes.map((c) => [web, first, taken].find((n) => JSON.stringify(c).includes(n)))
  expect(names).toEqual([web, taken])
})

test("a service with a taken name goes on with the objects that are left", async ({ page }) => {
  const name = `half-${Date.now()}`
  let rest: Apply | undefined
  await page.route("**/api/v1/projects/shop/apply", async (route) => {
    if (route.request().postDataJSON().done) {
      rest = route.request().postDataJSON() as Apply
      return route.continue()
    }
    const { body, applied } = await send(page, route, 1)
    const [done, failed] = body.writes.map((write, i) => written(write, "create", applied[i]))
    return refuse(route, 409, "already-exists", {
      applied: [done],
      failed: { step: 1, dryRun: false, object: failed },
    })
  })
  await page.goto("/projects/shop/create/image")
  await page.getByRole("textbox", { name: "Image", exact: true }).fill("nginx:1.29")
  await page.getByRole("textbox", { name: "Name", exact: true }).fill(name)
  await page.getByRole("button", { name: "More settings" }).click()
  await page.getByRole("textbox", { name: "Port" }).fill("80")
  await page.getByRole("button", { name: "Deploy", exact: true }).click()
  const stopped = page.getByRole("dialog", { name: /^Not finished: / })
  await expect(stopped.getByRole("button", { name: "Delete the 1 just created" })).toBeVisible()
  await expect(stopped.getByRole("button", { name: "Review again" })).toBeHidden()
  await stopped.getByRole("button", { name: "Apply the rest" }).click()
  await expect(stopped).toBeHidden()
  await expect.poll(() => rest?.done?.length).toBe(1)
  await expect
    .poll(async () => (await page.request.get("/api/v1/projects/shop")).text())
    .toContain(name)
})

test("a deletion something else uses by now is left out of the next review", async ({ page }) => {
  const names = ["web", "flags", "shared", "login"]
  const target = (name: string) =>
    name === "web"
      ? { apiVersion: "apps/v1", kind: "Deployment", plural: "deployments", name }
      : { apiVersion: "v1", kind: "ConfigMap", plural: "configmaps", name }
  const objects: Schemas.PlannedObject[] = names.map((name) => ({
    target: target(name),
    uid: `u-${name}`,
    write: { type: "delete", uid: `u-${name}` },
    change: 0,
    changes: [],
    owners: [],
  }))
  await page.route(
    "**/api/v1/projects/shop/plan",
    async (route) => {
      const restart = { op: "restart", workload: { kind: "Deployment", name: "web" } }
      const response = await route.fetch({ postData: { changes: [restart] } })
      const plan = (await response.json()) as Schemas.PlanResponse
      await route.fulfill({ response, json: { ...plan, objects } })
    },
    { times: 1 },
  )
  await page.route("**/api/v1/projects/shop/apply", (route) => {
    const { writes } = route.request().postDataJSON() as Apply
    const [web, , shared] = writes.map((write) => written(write, "delete"))
    return refuse(route, 409, "conflict", {
      applied: [web],
      failed: { step: 2, dryRun: true, object: shared },
    })
  })
  await page.goto("/projects/shop/services/Deployment/web?tab=settings")
  await page.getByRole("button", { name: "Delete service" }).click()
  const review = page.getByRole("dialog")
  await review.getByRole("textbox").fill("web")
  await review.getByRole("button", { name: "Delete", exact: true }).click()
  const stopped = page.getByRole("dialog", { name: /^Not finished: / })
  const planned = page.waitForRequest("**/api/v1/projects/shop/plan")
  await stopped.getByRole("button", { name: "Review again" }).click()
  const { changes } = (await planned).postDataJSON() as Schemas.ProjectPlanRequest
  expect(changes.map((c) => c.op === "delete" && c.name)).toEqual(["flags", "login"])
})

async function saveVariable(page: Page, reached: boolean) {
  await page.route("**/api/v1/projects/shop/apply", async (route) => {
    const { body } = await send(page, route, reached ? 1 : 0)
    const [object] = body.writes.map((write) => written(write, "patch"))
    await refuse(route, 503, "unavailable", {
      unknown: object,
      failed: { step: 0, dryRun: false, object },
    })
  })
  await page.goto("/projects/shop/services/Deployment/api?tab=variables")
  const panel = page.getByRole("tabpanel", { name: "Variables" })
  const name = `LOST_${Date.now()}`
  await panel.getByRole("button", { name: "Add variable" }).click()
  await panel.getByRole("textbox", { name: "Name", exact: true }).fill(name)
  await panel.getByRole("textbox", { name: `Value of ${name}` }).fill("1")
  await panel.getByRole("textbox", { name: `Value of ${name}` }).press("Enter")
  await page
    .locator("[data-slot=draft-bar]")
    .getByRole("button", { name: "Details", exact: true })
    .click()
  await page
    .getByRole("dialog", { name: "Save changes to api" })
    .getByRole("button", { name: "Save variables", exact: true })
    .click()
  const stopped = page.getByRole("dialog", { name: "Not finished: Save changes to api" })
  await expect(stopped).toContainText("Deployment shop/apiMay have been changed")
  await page.unrouteAll()
  return stopped
}

for (const reached of [true, false])
  test(`a change with a lost answer that ${reached ? "reached" : "didn't reach"} the cluster is finished`, async ({
    page,
  }) => {
    const stopped = await saveVariable(page, reached)
    // The demo has no controller to finish the replacement.
    await change(page, "getServiceRollout", ["shop", "deployment", "api"], (rollout) => ({
      ...rollout,
      status: "done" as const,
      updatedReady: rollout.desired,
      updated: rollout.desired,
      old: 0,
    }))
    await stopped.getByRole("button", { name: "Apply the rest", exact: true }).click()
    await expect(page.getByText("Applied", { exact: true })).toBeVisible()
    await expect(stopped).toBeHidden()
    await expect(
      page.locator("[data-slot=draft-bar]").getByRole("button", { name: "Details", exact: true }),
    ).toBeHidden()
  })

test("a lost answer that can't be read back stays unknown", async ({ page }) => {
  const stopped = await saveVariable(page, false)
  await page.route("**/api/v1/projects/shop/apply", (route) =>
    refuse(route, 503, "unavailable", {}),
  )
  const refused = page.waitForResponse("**/api/v1/projects/shop/apply")
  await stopped.getByRole("button", { name: "Apply the rest", exact: true }).click()
  await refused
  await expect(stopped).toContainText("Deployment shop/apiMay have been changed")
  await expect(stopped.getByRole("button", { name: "Apply the rest", exact: true })).toBeVisible()
})

test("a partial restart names the refused service and the ones still waiting", async ({ page }) => {
  let missed: string[] = []
  await page.route("**/api/v1/projects/shop/apply", async (route) => {
    const { body, applied } = await send(page, route, 1)
    const [first, second] = body.writes.map((write, i) => written(write, "patch", applied[i]))
    missed = body.writes.slice(1).map((write) => write.target.name)
    await refuse(route, 403, "forbidden", {
      applied: [first],
      failed: { step: 1, dryRun: false, object: second },
    })
  })
  await page.goto("/projects/shop?view=list")
  const table = page.getByRole("table", { name: "Services" })
  for (const name of ["api", "web", "worker"])
    await table.getByRole("checkbox", { name, exact: true }).click()
  await page.getByRole("button", { name: "Restart", exact: true }).click()
  await page.getByRole("dialog").getByRole("button", { name: "Restart" }).click()
  const stopped = page.getByRole("dialog", { name: /^Not finished/ })
  await expect(stopped).toBeVisible()
  await expect(stopped).toContainText(
    `Couldn't restart ${new Intl.ListFormat("en").format(missed)}.`,
  )
})
