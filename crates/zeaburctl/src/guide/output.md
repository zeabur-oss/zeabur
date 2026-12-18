# Output and exit codes

Results go to stdout. Messages and progress go to stderr, so you can save a result with `>`.

| Command | stdout | `--output json` |
|---|---|---|
| `doctor` | The report | Yes |
| `templates export` | YAML for `kubectl apply --server-side` | Errors only |
| `components export` | YAML, or shell commands for `--format helm` | Errors only |
| `up` | Nothing in text; with `--output json`, the upload and its `BuildRun` | Yes |
| `guide` | This guide, as Markdown | Errors only |

`templates export` writes to stderr each component that the cluster lacks, with the
`zeaburctl components export` command that installs it when Zeabur Catalog has one, and each
component it could not check.

## doctor

```sh
zeaburctl doctor --context prod --output json
```

The JSON is one object, `{"checks": [{"name", "status", "findings", "fix"}]}`. `status` is `ok`,
`warning`, `critical`, `skipped` or `error`.

| Exit code | Meaning |
|---|---|
| 0 | Nothing needs attention. Some checks can be `skipped` |
| 1 | A warning |
| 2 | A critical problem, or an invalid command line |
| 3 | zeaburctl cannot reach the cluster, or cannot run the checks |

Critical wins over warning, and warning wins over error. `skipped` does not change the exit code:
read `checks` to find skipped checks.

## up

```sh
zeaburctl up ./site --project shop --service site --context prod --output json
```

The JSON is one object:

```json
{"project": "shop", "service": "site", "digest": "sha256:…", "buildRun": {"name": "site-x7k2p", "namespace": "shop"}}
```

`digest` names the uploaded folder. `buildRun` is the run that builds that digest, which can be
an earlier run when the same folder was uploaded before. It is `null` when `up` cannot find such a run
within 60 seconds. `up` does not wait for the build to finish.

## Errors

Every command takes `--output json`. With it, an error is one JSON object, the last line on stderr.
Progress lines can come before it.

```json
{"kind": "needs_input", "detail": "Name the service with --service.", "next": ["zeaburctl guide upload"]}
```

`kind` is one of:

- `failed`: the command ran and failed. Read `detail`.
- `invalid_command_line`: a flag or value is wrong. Read `detail` and fix the command line.
- `unreachable`: zeaburctl cannot reach the cluster or Zeabur Catalog. Ask the person to check the
  network and the cluster.
- `cannot_check`: zeaburctl reached what it needs, but cannot run the check: the kubeconfig cannot
  be read or names no usable context, or the cluster forbids a read. Ask the person to fix the
  kubeconfig or the rights.
- `needs_input`: a value or a decision is missing. Ask the person for it. Do not guess one.

`next` lists commands to run next, and can be empty. It never holds a secret, a token or a link.

Without `--output json`, an error is text on stderr that starts with `error:`. An invalid command
line adds the usage.

## Exit codes

`doctor` uses the table above. Every other command uses this one:

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 2 | Failed, or an invalid command line, such as an unknown option, value or guide topic |
| 3 | zeaburctl cannot reach the cluster or Zeabur Catalog, or cannot run the check |
| 4 | The person must decide: a value or `--yes` is missing |

## Without a terminal

When stdin or stderr is not a terminal, zeaburctl asks nothing. A missing value exits 4, and
`detail` names the flag that gives it. A change that the command line does not name, such as
making a missing service, needs `--yes`.
