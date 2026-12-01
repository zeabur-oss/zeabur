import { describe, expect, test } from "bun:test";
import { parseVersion } from "./versions";

describe("parseVersion", () => {
  test("takes a normal version and a pre-release", () => {
    expect(parseVersion("v0.1.2")).toEqual({
      tag: "v0.1.2",
      plain: "0.1.2",
      prerelease: false,
    });
    expect(parseVersion("v0.1.2-beta.1")).toEqual({
      tag: "v0.1.2-beta.1",
      plain: "0.1.2-beta.1",
      prerelease: true,
    });
    expect(parseVersion("v1.0.0-rc.1.x-y")?.prerelease).toBe(true);
  });

  test("refuses build metadata, a missing v and what SemVer refuses", () => {
    for (const tag of [
      "v0.1.2+build.1",
      "v0.1.2-beta.1+build.1",
      "0.1.2",
      "v0.1",
      "v01.1.2",
      "v0.1.2-",
      "v0.1.2-beta..1",
      "v0.1.2-01",
      "v0.1.2-beta_1",
    ])
      expect(parseVersion(tag)).toBeUndefined();
  });
});
