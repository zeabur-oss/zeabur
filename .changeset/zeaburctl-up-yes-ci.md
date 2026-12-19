---
default: patch
---

# The GitHub Actions example for `zeaburctl up` makes the service on its first run

The workflow in "Deploy from outside the cluster" now passes `--yes`, so its first run makes the service instead of stopping with exit code `4`. The page says what `--yes` does in CI.
