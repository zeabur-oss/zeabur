// Paths from `/`, without a `/` at their end.
export const join = (folder: string, name: string) =>
  folder === "/" ? `/${name}` : `${folder}/${name}`
export const parentOf = (path: string) => path.slice(0, path.lastIndexOf("/")) || "/"
export const nameOf = (path: string) => path.slice(path.lastIndexOf("/") + 1)

/** Whether `path` is `folder` or below it. */
export const within = (path: string, folder: string) =>
  folder === "/" || path === folder || path.startsWith(`${folder}/`)

/** Each folder on the way to `path`, and `path`, without `/`. */
export function stepsOf(path: string): { path: string; name: string }[] {
  let at = "/"
  return path
    .split("/")
    .slice(1)
    .filter((name) => name !== "")
    .map((name) => {
      at = join(at, name)
      return { path: at, name }
    })
}
