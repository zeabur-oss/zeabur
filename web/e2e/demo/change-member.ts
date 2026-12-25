import type { APIRequestContext } from "@playwright/test"

import type { MemberChange, MemberPlan } from "../../src/api/zeabur.ts"
import { expect } from "../fixtures"

/** A change that another admin makes while a page is open. */
export async function changeMember(request: APIRequestContext, change: MemberChange) {
  const planned = await request.post("/api/v1/members/plan", { data: change })
  expect(planned.ok()).toBe(true)
  const { writes } = (await planned.json()) as MemberPlan
  const applied = await request.post("/api/v1/members/apply", { data: { change, writes } })
  expect(applied.ok()).toBe(true)
}
