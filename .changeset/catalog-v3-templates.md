---
default: patch
---

# Templates from Zeabur Catalog's format v3

Zeabur reads Zeabur Catalog's templates in format v3, from `https://oss-catalog.zeabur.com/v3/`: plain Kubernetes YAML that each input changes. Earlier Zeabur releases keep reading `/v2/`.

On the deploy form, an input with a fixed set of values is a select, and each refused value says what it must look like: a choice, a number in a range, a length or a pattern. An inline release with inputs, such as Victoria Logs' storage class, shows those inputs in the component settings.

`zeaburctl templates export` takes every input with `--set`, the domain and the cluster issuer too: `--set domain=rss.example.com --set clusterIssuer=letsencrypt`. The `--domain` and `--cluster-issuer` options are removed. If a required input is missing, the command prints nothing and names the input.
