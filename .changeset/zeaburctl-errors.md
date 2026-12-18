---
default: patch
---

# zeaburctl errors are JSON for agents, with one table of exit codes

Every zeaburctl command now takes `--output json`. With it, an error is one JSON object on stderr with `kind`, `detail` and `next`, the commands to run next. A failed command exits with `2`, and `3` when zeaburctl cannot reach the cluster or Zeabur Catalog. `doctor` keeps its own exit codes.

Without a terminal, zeaburctl never asks. A missing value exits with `4` and names the option. In a script, `zeaburctl up` now makes a missing service only with `--yes`. An error without `--output json` starts with `error:` instead of `zeaburctl:`.
