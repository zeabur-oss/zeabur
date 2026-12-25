/** Saves text as a file. An object URL, unlike a data URL, keeps it out of the browser's list of
 * downloads. */
export function saveText(name: string, text: string) {
  const href = URL.createObjectURL(new Blob([text]))
  Object.assign(document.createElement("a"), { href, download: name }).click()
  window.setTimeout(() => URL.revokeObjectURL(href), 1000)
}
