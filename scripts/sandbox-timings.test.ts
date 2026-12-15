import { expect, test } from "bun:test";
import { sandboxTimings } from "./sandbox-timings";

const entry = (ms: string, msg: string) =>
  `2026-12-11T06:11:20Z time="2026-12-11T06:06:00.${ms}Z" level=info msg=${JSON.stringify(msg)}`;
const run = 'RunPodSandbox for name:"traefik" uid:"a" namespace:"kube-system"';
const stop = 'StopPodSandbox for "b"';
test("times overlapping calls and separates a failed attempt from its retry", () => {
  const log = [
    entry("010", run),
    entry("020", stop),
    entry("100", run + " failed, error"),
    entry("120", run),
    entry("135", stop + " returns successfully"),
    entry("321000123", run + ' returns sandbox id "c"'),
  ].join("\n");
  expect(sandboxTimings(log)).toEqual({
    run: { completed: 1, maxMs: 201 },
    stop: { completed: 1, maxMs: 115 },
    failed: 1,
    pending: 0,
    unmatched: 0,
  });
});
test("a truncated trace has no invented duration", () => {
  const log = [
    entry("001", stop + " returns successfully"),
    entry("100", run),
  ].join("\n");
  expect(sandboxTimings(log)).toMatchObject({
    run: { completed: 0, maxMs: null },
    pending: 1,
    unmatched: 1,
  });
  expect(
    sandboxTimings("FailedCreatePodSandBox: DeadlineExceeded").run.maxMs,
  ).toBeNull();
});

test("ignores the diagnostic copy of a call outside the comparison group", () => {
  const trace = [
    entry("020", stop),
    entry("035", stop + " returns successfully"),
  ].join("\n");
  const log = [
    trace,
    "##[group]k3s sandbox startup (ARM64)",
    trace,
    "##[endgroup]",
    trace,
  ].join("\n");
  expect(sandboxTimings(log).stop).toEqual({ completed: 1, maxMs: 15 });
});
