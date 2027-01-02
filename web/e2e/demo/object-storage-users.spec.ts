import type { Schemas } from "../../src/api/client"
import { expect, test } from "../fixtures"

const store = "/projects/lab/object-storage/files"

test("revoking a key and deleting the store name the service that loads its whole Secret", async ({
  page,
}) => {
  const labels = { app: "cdn-sync" }
  const container = {
    name: "cdn-sync",
    image: "ghcr.io/acme/cdn-sync:1.0",
    envFrom: [{ secretRef: { name: "files-cdn" } }],
  }
  const template = { metadata: { labels }, spec: { containers: [container] } }
  const object = {
    apiVersion: "apps/v1",
    kind: "Deployment",
    metadata: { name: "cdn-sync", labels },
    spec: { replicas: 1, selector: { matchLabels: labels }, template },
  }
  const changes: Schemas.Change[] = [{ op: "create", object }]
  const project = "/api/v1/projects/lab"
  const planned = await page.request.post(`${project}/plan`, { data: { changes } })
  const { objects } = (await planned.json()) as Schemas.PlanResponse
  const writes = objects.map(({ target, write }) => ({ target, write }))
  const applied = await page.request.post(`${project}/apply`, { data: { changes, writes } })
  expect(applied.ok()).toBe(true)

  await page.goto(`${store}?tab=connection`)
  await expect(page.getByRole("region", { name: "Services that use it" })).toContainText(
    "Gets every value of the connection Secret",
  )
  await page.getByRole("button", { name: "Actions for files-cdn" }).click()
  await page.getByRole("menuitem", { name: "Revoke key" }).click()
  const dialog = page.getByRole("dialog")
  await expect(dialog).toContainText("cdn-sync uses files-cdn and will lose access to the files.")
  await dialog.getByRole("button", { name: "Cancel" }).click()

  await page.goto(`${store}?tab=settings`)
  await page.getByRole("button", { name: "Delete object storage" }).click()
  await expect(dialog).toContainText("Bucket products")
  await expect(dialog).toContainText("cdn-sync uses files and will lose access to the files.")
  // The store's own name, not a bucket's that goes with it.
  await expect(dialog.getByRole("textbox", { name: "Type files to confirm" })).toBeVisible()
})
