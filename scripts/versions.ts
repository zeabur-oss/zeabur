// Release versions. A version is vX.Y.Z or vX.Y.Z-<pre-release> (SemVer 2.0.0 §9); build metadata
// (§10) is refused, as an image tag cannot hold its `+`.

const number = "(0|[1-9]\\d*)";
const identifier = "(?:0|[1-9]\\d*|\\d*[A-Za-z-][0-9A-Za-z-]*)";
const pattern = new RegExp(
  `^v${number}\\.${number}\\.${number}(?:-(${identifier}(?:\\.${identifier})*))?$`,
);

export type Version = { tag: string; plain: string; prerelease: boolean };

export function parseVersion(tag: string): Version | undefined {
  const m = pattern.exec(tag);
  if (!m) return undefined;
  return { tag, plain: tag.slice(1), prerelease: m[4] !== undefined };
}
