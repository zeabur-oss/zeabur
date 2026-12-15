// Compare the cluster job's archived containerd traces (#1681). GitHub timestamps
// are when the log was printed, several minutes after a failed rollout.
export function sandboxTimings(log: string) {
  const pending = new Map<string, number[]>();
  const run: number[] = [];
  const stop: number[] = [];
  let failed = 0,
    unmatched = 0;
  // A failed rollout also dumps a node log tail before the comparison group.
  const group = log.indexOf("##[group]k3s sandbox startup");
  const trace =
    group < 0 ? log : (log.slice(group).split("##[endgroup]")[0] ?? "");
  for (const line of trace.split("\n")) {
    const record = /\btime="([^"]+)".*?\bmsg="((?:[^"\\]|\\.)*)"/.exec(line);
    if (!record) continue;
    const at = Date.parse(record[1]!);
    const call =
      /^(Run|Stop)PodSandbox for (.+?)( returns (?:sandbox id .+|successfully)| failed, error)?$/.exec(
        record[2]!,
      );
    if (!call || !Number.isFinite(at)) continue;
    const key = call[1] + ":" + call[2];
    const queue = pending.get(key) ?? [];
    if (!call[3]) {
      queue.push(at);
      pending.set(key, queue);
      continue;
    }
    const start = queue.shift();
    if (start === undefined || at < start) {
      unmatched++;
      continue;
    }
    if (call[3].startsWith(" failed")) {
      failed++;
      continue;
    }
    (call[1] === "Run" ? run : stop).push(at - start);
  }
  const summary = (ms: number[]) => ({
    completed: ms.length,
    maxMs: ms.length ? Math.max(...ms) : null,
  });
  return {
    run: summary(run),
    stop: summary(stop),
    failed,
    unmatched,
    pending: Array.from(pending.values()).reduce((n, q) => n + q.length, 0),
  };
}
if (import.meta.main)
  console.log(JSON.stringify(sandboxTimings(await Bun.stdin.text())));
