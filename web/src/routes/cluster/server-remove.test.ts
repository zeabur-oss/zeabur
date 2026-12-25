import { expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { needsConfirmation } from "@/routes/cluster/server-remove"

const asks = (warning: Schemas.MaintenanceWarning) => needsConfirmation({ warnings: [warning] })

test("removing a server asks first when what goes with it could not be read", () => {
  expect(asks({ type: "serversNotChecked" })).toBe(true)
  expect(asks({ type: "dataNotChecked" })).toBe(true)
  expect(asks({ type: "podsLeft", pods: 2 })).toBe(false)
})
