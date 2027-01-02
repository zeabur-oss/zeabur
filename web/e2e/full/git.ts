import type { Page } from "@playwright/test"

import type { ProjectBuilds } from "../../src/api/zeabur.ts"
import { projectDocument } from "../api.ts"
import { expect } from "../fixtures.ts"
import { toast } from "./members.ts"

/** Deletes the service from its page with what it made: its Build, its Kubernetes Service and
 * its `-env` Secret are gone after, and so are the objects in `also`, which the plan names. */
export async function deleteService(
  page: Page,
  project: string,
  service: string,
  { also = [`Build ${service}`], select = [] }: { also?: string[]; select?: string[] } = {},
) {
  const builds = async () => {
    const answer = await page.request.get(`/api/v1/projects/${encodeURIComponent(project)}/builds`)
    expect(answer.ok()).toBe(true)
    const body = (await answer.json()) as ProjectBuilds
    expect(body.error).toBeFalsy()
    return body.builds.map((b) => b.name)
  }
  const deployment = `Deployment ${service}`
  const related = [deployment, `Service ${service}`, `Secret ${service}-env`, ...also, ...select]
  const remaining = async () => {
    const body = await projectDocument(page, project)
    const listed = [...body.services, ...body.resources]
      .map((r) => `${r.kind === "PersistentVolumeClaim" ? "Disk" : r.kind} ${r.name}`)
      .filter((name) => related.includes(name))
    if (also.includes(`Build ${service}`) && (await builds()).includes(service))
      listed.push(`Build ${service}`)
    return listed
  }
  expect(await remaining()).toEqual(expect.arrayContaining([deployment, ...also, ...select]))
  await page.goto(`/projects/${encodeURIComponent(project)}/services/Deployment/${service}`)
  await page
    .locator("main header")
    .first()
    .getByRole("button", { name: "More", exact: true })
    .click()
  await page.getByRole("menuitem", { name: "Delete service" }).click()
  const plan = page.getByRole("dialog", { name: `Delete service ${service}` })
  for (const object of also) await expect(plan).toContainText(object)
  for (const object of select) await plan.getByRole("checkbox", { name: object }).check()
  // A name is typed only when a disk goes too: the disk's.
  const disk = select.find((object) => object.startsWith("Disk "))?.slice("Disk ".length)
  if (disk) await plan.getByRole("textbox", { name: `Type ${disk} to confirm` }).fill(disk)
  await plan.getByRole("button").last().click()
  await expect(toast(page, "Applied")).toBeVisible({ timeout: 30_000 })
  // A disk stays until the last pod that uses it is gone.
  await expect.poll(remaining, { timeout: 120_000 }).toEqual([])
}
