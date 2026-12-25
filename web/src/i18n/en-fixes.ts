// The general fix for each kind of problem, as the server sends it. Every language compares the
// server's text with these, so they stay apart from the rest of the English texts.
export const fixes = {
  "problem.fix.bad-request": "Check the request and try again.",
  "problem.fix.unauthenticated": "Sign in again.",
  "problem.fix.signed-out": "Sign in again.",
  "problem.fix.forbidden": "Ask a cluster administrator for access, or use an account that has it.",
  "problem.fix.quota-exceeded":
    "Ask for less, free some of what the project uses, or ask a cluster administrator to raise the limit.",
  "problem.fix.policy-denied":
    "Change what the policy names, or ask a cluster administrator about the policy.",
  "problem.fix.not-found": "Reload the page to see what the cluster has now.",
  "problem.fix.log-unavailable": "Read the current run's log, or wait a moment and refresh.",
  "problem.fix.conflict": "Read the details, change what they name, then try again.",
  "problem.fix.already-exists": "Choose another name, or delete the one that exists.",
  "problem.fix.expired": "Reload the page to ask again.",
  "problem.fix.changed": "Review again to start from its current state.",
  "problem.fix.managed":
    "Change it where the managing tool reads it, such as Helm values or a Git repository. Restarting still works here.",
  "problem.fix.plan-expired": "Review the changes again.",
  "problem.fix.system-namespace":
    "Choose another name. Names starting with kube- and Zeabur's own namespaces are reserved.",
  "problem.fix.invalid": "Correct the fields the cluster names in the details, then try again.",
  "problem.fix.refused": "Change what the details name, then try again.",
  "problem.fix.too-many-requests": "Wait a moment and try again.",
  "problem.fix.unavailable":
    "Check that the cluster is running and that this machine can reach it.",
  "problem.fix.internal": "Try again. If it keeps happening, report it with the details.",
  "problem.fix.cluster-error":
    "Read the details. A part of the cluster, such as an admission webhook, may be down.",
}
