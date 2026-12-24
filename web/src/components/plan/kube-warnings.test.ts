import { describe, expect, test } from "bun:test"

import type { Schemas } from "@/api/client"
import { kubeNotes, warnedObject } from "@/components/plan/kube-warnings"
import { translator } from "@/i18n"
import { en } from "@/i18n/en"
import { zhTW } from "@/i18n/zh-TW"
import { kubeObject, plannedObject } from "@/test/fixtures"

const restricted =
  'would violate PodSecurity "restricted:latest": unrestricted capabilities (container "nginx" must set securityContext.capabilities.drop=["ALL"]), runAsNonRoot != true (pod or container "nginx" must set securityContext.runAsNonRoot=true)'
const image = {
  path: "spec.template.spec.containers[name=nginx].image",
  before: "nginx",
  after: "kk",
}
const deprecated =
  "autoscaling/v2beta2 HorizontalPodAutoscaler is deprecated in v1.23+, unavailable in v1.26+; use autoscaling/v2 HorizontalPodAutoscaler"

const object = (name: string, warnings: string[], over: Partial<Schemas.PlannedObject> = {}) =>
  warnedObject(
    plannedObject({
      target: { apiVersion: "apps/v1", kind: "Deployment", name, plural: "deployments" },
      before: kubeObject(),
      changes: [image],
      warnings,
      ...over,
    }),
  )

const zh = translator(zhTW)
const english = translator(en)

describe("a Pod Security warning", () => {
  test("says an image change did not cause it and does not wait on it", () => {
    const nginx = [object("nginx", [restricted])]
    expect(kubeNotes(zh, nginx, "baseline")).toStrictEqual([
      {
        text: "nginx 在變更前就沒有達到「嚴格」的安全標準。此專案不要求這項標準，所以不影響這次變更。要達到標準，可以到服務的「設定」調整安全性。",
        health: "idle",
        raw: [restricted],
        open: false,
      },
    ])
    expect(kubeNotes(english, nginx, "baseline")[0]?.text).toBe(
      "nginx already fell short of the Strict security standard before this change. This project doesn't require it, so this change isn't affected. To meet the standard, change Security in the service's Settings.",
    )
  })

  test("says the replicas will not start where the project enforces the level", () => {
    const [note] = kubeNotes(zh, [object("nginx", [restricted])], "restricted")
    expect(note?.health).toBe("fail")
    expect(note?.text).toBe(
      "nginx 在變更前就沒有達到「嚴格」的安全標準。此專案要求達到「嚴格」，所以新的副本會無法啟動。請先到服務的「設定」調整安全性。",
    )
  })

  test("promises nothing about the project when its level is not known", () => {
    expect(kubeNotes(zh, [object("nginx", [restricted])])[0]?.text).toBe(
      "nginx 在變更前就沒有達到「嚴格」的安全標準。",
    )
  })

  test("is news when the change touches what the standard reads, or creates the object", () => {
    const volume = { path: "spec.template.spec.volumes[name=host].hostPath.path", after: "/" }
    const texts = [
      object("nginx", [restricted], { changes: [image, volume] }),
      object("nginx", [restricted], { before: null }),
    ].map((one) => kubeNotes(zh, [one])[0]?.text)
    expect(texts).toStrictEqual([
      "nginx 沒有達到「嚴格」的安全標準。",
      "nginx 沒有達到「嚴格」的安全標準。",
    ])
  })

  // The volume may break the level the project does enforce, which the warning does not say.
  test("does not promise that a change to what the standard reads is let through", () => {
    const volume = { path: "spec.template.spec.volumes[name=host].hostPath.path", after: "/" }
    const nginx = [object("nginx", [restricted], { changes: [volume] })]
    expect(kubeNotes(zh, nginx, "baseline")[0]?.text).toBe(
      "nginx 沒有達到「嚴格」的安全標準。此專案不要求這項標準。要達到標準，可以到服務的「設定」調整安全性。",
    )
  })

  test("of several services is one sentence, with Kubernetes's words for each", () => {
    const notes = kubeNotes(english, [
      object("web", [restricted], { before: null }),
      object("api", [restricted], { before: null }),
    ])
    expect(notes).toStrictEqual([
      {
        text: "web and api fall short of the Strict security standard.",
        health: "warn",
        raw: [`Deployment/web: ${restricted}`, `Deployment/api: ${restricted}`],
        open: false,
      },
    ])
  })
})

test("any other warning keeps Kubernetes's words in view", () => {
  const target = { apiVersion: "v1", kind: "ConfigMap", name: "shop", plural: "configmaps" }
  const said = [object("shop", [deprecated], { target })]
  expect(kubeNotes(zh, said, "baseline")).toStrictEqual([
    {
      text: "Kubernetes 對設定檔 shop 提出警告，但不會阻擋這次變更。",
      health: "warn",
      raw: [deprecated],
      open: true,
    },
  ])
})
