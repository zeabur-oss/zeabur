import type { CDPSession, Page } from "@playwright/test"

import { expect } from "../fixtures.ts"

// Passkeys live in Chromium's virtual authenticator, a user-verifying platform authenticator
// (https://chromedevtools.github.io/devtools-protocol/tot/WebAuthn/).

async function stored(cdp: CDPSession, authenticatorId: string) {
  return (await cdp.send("WebAuthn.getCredentials", { authenticatorId })).credentials
}
type Passkey = Awaited<ReturnType<typeof stored>>[number]

/** Each page (a popup too) has authenticators of its own, so a popup gets a copy of the passkeys. */
export async function authenticator(page: Page, passkeys: Passkey[] = []) {
  const cdp = await page.context().newCDPSession(page)
  await cdp.send("WebAuthn.enable", { enableUI: false })
  const { authenticatorId } = await cdp.send("WebAuthn.addVirtualAuthenticator", {
    options: {
      protocol: "ctap2",
      transport: "internal",
      hasResidentKey: true,
      hasUserVerification: true,
      isUserVerified: true,
      automaticPresenceSimulation: true,
    },
  })
  for (const credential of passkeys) {
    await cdp.send("WebAuthn.addCredential", { authenticatorId, credential })
  }
  return {
    passkeys: () => stored(cdp, authenticatorId),
    /** Takes the authenticator away, as if the device were put down. */
    remove: () => cdp.send("WebAuthn.removeVirtualAuthenticator", { authenticatorId }),
  }
}

/** Opens a setup link from `setup-link` or an invitation and adds a passkey. */
export async function enrol(page: Page, link: string) {
  await page.goto(link)
  await page.getByRole("button", { name: "Create passkey" }).click()
  await expect(page.getByRole("heading", { name: "You’re all set" })).toBeVisible()
}

/** The virtual authenticator may answer the page's autofill (conditional mediation) before the
 * button is clicked; either way counts. */
export async function signInAtZeaburIdentity(page: Page, identity: string) {
  await expect(page).toHaveURL((url) => url.origin === identity)
  const left = page
    .waitForURL((url) => url.origin !== identity, { timeout: 30_000 })
    // A popup may close itself as soon as it is back.
    .catch((error: unknown) => {
      if (!page.isClosed()) throw error
    })
  await Promise.race([
    left,
    page
      .getByRole("button", { name: "Sign in with a passkey" })
      .click({ timeout: 30_000 })
      .catch(() => left),
  ])
  await left
}
