import pathlib, sys
def sub(p, *prs):
    f = pathlib.Path(p); s = f.read_text()
    for a, b in prs:
        assert s.count(a) >= 1, (p, a)
        s = s.replace(a, b, 1)
    f.write_text(s)
skip = ('    restarted(dev)?;\n    from_outside', '    from_outside')
variant = sys.argv[1]
if variant in ("rights", "keel"):
    s = pathlib.Path("xtask/src/e2e.rs").read_text()
    i = s.index('    dev.cmd(dev.root.join("scripts/e2e-browser.sh"), BROWSER)'); j = s.index("    from_outside(dev, profile)?;")
    more = ""
    if variant == "keel":
        more = '    dev.kubectl().args(["-n", "keel", "scale", "deployment", "--all", "--replicas=0"]).run()?;\n'
    pathlib.Path("xtask/src/e2e.rs").write_text(s[:i] + more + "    let _ = (BROWSER, restarted);\n" + s[j:])
if variant == "rights":
    t = "deploy/chart/zeabur/templates/"
    f = pathlib.Path(t + "terminals.yaml")
    sub(f, ('verbs: ["create", "get", "list", "delete"]', 'verbs: ["create", "get", "list", "delete", "patch"]'))
    f.write_text(f.read_text() + """
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRole
metadata: {name: zeabur-broken}
rules: [{apiGroups: [""], resources: [nodes], verbs: [list]}]
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRoleBinding
metadata: {name: zeabur-broken}
roleRef: {apiGroup: rbac.authorization.k8s.io, kind: ClusterRole, name: zeabur-broken}
subjects: [{kind: ServiceAccount, name: zeabur, namespace: zeabur}]
""")
    r = pathlib.Path("deploy/chart/zeabur/files/member-roles.yaml"); s = r.read_text()
    a = s.index("zeabur-project-developer:"); m = s.index("zeabur-member:\n") + len("zeabur-member:\n")
    dev = s[a:].replace("[pods/exec, pods/attach, pods/portforward]", "[pods/exec, pods/attach]", 1).replace("verbs: [create, update, patch, delete]", "verbs: [create, update, delete]", 0)
    k = "    resources: [deployments, statefulsets, daemonsets]\n    verbs: [create, update, patch, delete]"
    assert k in dev
    dev = dev.replace(k, k.replace("patch, ", ""), 1)
    s = s[:m] + '  - apiGroups: [""]\n    resources: [serviceaccounts]\n    verbs: [list]\n' + s[m:a] + dev
    r.write_text(s)
    sub(t + "system-hosts.yaml", ("variables.owner || !variables.claims", "true || variables.owner || !variables.claims"))
if variant == "removal":
    f = pathlib.Path("deploy/chart/zeabur/templates/terminals.yaml")
    f.write_text(f.read_text() + """
---
apiVersion: rbac.authorization.k8s.io/v1
kind: ClusterRole
metadata: {name: zeabur-broken, annotations: {helm.sh/resource-policy: keep}}
rules: []
""")

if variant == "record":
    sub("xtask/src/e2e.rs", ("    let memory = memory::idle(dev)?;", """    let start = std::time::Instant::now();
    while start.elapsed() < Duration::from_mins(5) {
        let pods = dev.kubectl().args(["-n", "zeabur", "get", "pods", "-o"]).arg(r"jsonpath={range .items[*]}{.metadata.name} {.status.containerStatuses[0].state.running.startedAt} {end}").read()?;
        let raw = dev.kubectl().args(["get", "--raw", "/api/v1/nodes/k3d-zeabur-dev-server-0/proxy/stats/summary"]).read()?;
        let all: serde_json::Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
        for pod in all["pods"].as_array().into_iter().flatten() {
            if pod["podRef"]["namespace"] == "zeabur" {
                output::error(&format!("RECORD {:?} {} {} {} | {pods}", start.elapsed(), pod["podRef"]["name"], pod["memory"]["time"], pod["memory"]["rssBytes"]));
            }
        }
        std::thread::sleep(Duration::from_secs(8));
    }
    let memory = memory::idle(dev)?;"""))
