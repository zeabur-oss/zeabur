import { createHash, randomBytes } from "node:crypto"
import { createServer } from "node:http"
import type { AddressInfo } from "node:net"

import type { Page } from "@playwright/test"

import { expect, test } from "../fixtures.ts"
import { signInAtZeaburIdentity } from "./identity.ts"
import { signInAdmin } from "./members.ts"

// An app with a secret, connected on the page, signs a person in with Zeabur Identity until it is
// disconnected. scripts/e2e-browser.sh sets, besides ZEABUR_E2E_URL:
//
//   ZEABUR_E2E_APPS_ADMIN_LINK   an invitation for the admin account `e2e-apps-admin`
const adminLink = process.env.ZEABUR_E2E_APPS_ADMIN_LINK ?? ""

interface Provider {
  issuer: string
  authorization_endpoint: string
  token_endpoint: string
}

/** The app: a web server that only receives the answer to its sign-ins. */
async function startApp() {
  const server = createServer((_, response) => response.end("signed in"))
  await new Promise<void>((listening) => server.listen(0, "127.0.0.1", listening))
  const { port } = server.address() as AddressInfo
  return { address: `http://127.0.0.1:${port}/callback`, stop: () => server.close() }
}

/** An authorization code request with PKCE (RFC 6749 section 4.1.1, RFC 7636 section 4.3). */
function signInRequest(provider: Provider, clientId: string, redirectUri: string) {
  const verifier = randomBytes(32).toString("base64url")
  const state = randomBytes(16).toString("base64url")
  const url = new URL(provider.authorization_endpoint)
  url.search = new URLSearchParams({
    response_type: "code",
    client_id: clientId,
    redirect_uri: redirectUri,
    scope: "openid profile",
    state,
    nonce: randomBytes(16).toString("base64url"),
    code_challenge: createHash("sha256").update(verifier).digest("base64url"),
    code_challenge_method: "S256",
  }).toString()
  return { url: url.href, state, verifier }
}

const claimsOf = (token: string) =>
  JSON.parse(Buffer.from(token.split(".")[1] ?? "", "base64url").toString()) as Record<
    string,
    unknown
  >

/** The value in the open drawer that `Copy <what>` copies. */
const shownValue = (page: Page, what: string) =>
  page
    .getByRole("dialog")
    .locator("dl > div")
    .filter({ hasText: what })
    .locator("input")
    .inputValue()

test.beforeAll(() => {
  if (!adminLink) throw new Error("ZEABUR_E2E_APPS_ADMIN_LINK is not set")
})

test("a connected app signs a person in, and no longer does once disconnected", async ({
  page,
}) => {
  test.setTimeout(240_000)
  const app = await startApp()
  const identity = new URL(adminLink).origin
  let provider!: Provider
  let clientId = ""
  let secret = ""

  await test.step("connect the app", async () => {
    await signInAdmin(page, adminLink)
    await page.goto("/members/apps")
    await expect(page.getByRole("region", { name: "Used by Zeabur" })).toContainText(
      "zeabur.localhost",
    )
    await page.getByRole("button", { name: "Connect app" }).click()
    const form = page.getByRole("dialog", { name: "Connect an app" })
    await form.getByRole("textbox", { name: "App name" }).fill("E2E app")
    await form.getByRole("textbox", { name: "Sign-in address 1" }).fill(app.address)
    await form.getByRole("button", { name: "Review changes" }).click()
    await expect(form).toContainText(app.address)
    await form.getByRole("button", { name: "Connect app" }).click()
    const shown = page.getByRole("dialog", { name: "E2E app is connected" })
    await expect(shown).toBeVisible({ timeout: 30_000 })
    const issuer = await shownValue(page, "Issuer URL")
    clientId = await shownValue(page, "Client ID")
    secret = await shownValue(page, "Client secret")
    await shown.getByRole("button", { name: "Copy Client secret" }).click()
    await shown.getByRole("button", { name: "Done" }).click()
    const found = await page.request.get(
      `${issuer.replace(/\/$/, "")}/.well-known/openid-configuration`,
    )
    provider = (await found.json()) as Provider
    expect(provider.issuer).toBe(issuer)
  })

  /** Exchanges the code of a fresh sign-in, with `password` as the app's secret. */
  const signIn = async (password: string) => {
    // Without a session at Zeabur Identity, the person signs in again.
    await page.context().clearCookies({ domain: new URL(identity).hostname })
    const request = signInRequest(provider, clientId, app.address)
    await page.goto(request.url)
    await signInAtZeaburIdentity(page, identity)
    const back = new URL(page.url())
    expect(back.origin + back.pathname).toBe(app.address)
    expect(back.searchParams.get("state")).toBe(request.state)
    return page.request.post(provider.token_endpoint, {
      headers: {
        authorization: `Basic ${Buffer.from(`${clientId}:${password}`).toString("base64")}`,
      },
      form: {
        grant_type: "authorization_code",
        code: back.searchParams.get("code") ?? "",
        redirect_uri: app.address,
        code_verifier: request.verifier,
      },
    })
  }

  await test.step("the app gets the person who signed in, only with its secret", async () => {
    expect((await signIn("not-the-secret")).status()).toBe(401)
    const answer = await signIn(secret)
    expect(answer.status(), await answer.text()).toBe(200)
    const { id_token } = (await answer.json()) as { id_token: string }
    const { iss, aud } = claimsOf(id_token)
    expect(iss).toBe(provider.issuer)
    expect([aud].flat()).toContain(clientId)
  })

  await test.step("a disconnected app cannot start a sign-in", async () => {
    await page.goto("/members/apps")
    await page.getByRole("button", { name: "E2E app", exact: true }).click()
    await page.getByRole("dialog").getByRole("button", { name: "Disconnect" }).click()
    const ask = page.getByRole("dialog", { name: "Disconnect E2E app?" })
    await ask.getByRole("button", { name: "Disconnect" }).click()
    await expect(page.getByRole("button", { name: "E2E app", exact: true })).toHaveCount(0)
    await expect
      .poll(
        async () => {
          const { url } = signInRequest(provider, clientId, app.address)
          return (await page.goto(url))?.status()
        },
        { timeout: 30_000 },
      )
      .toBeGreaterThanOrEqual(400)
  })
  app.stop()
})
