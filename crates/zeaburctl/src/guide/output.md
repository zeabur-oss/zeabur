# Output and exit codes

Results go to stdout. Messages and progress go to stderr, so you can save a result with `>`.

| Command | stdout | `--output json` |
|---|---|---|
| `doctor` | The report | Yes |
| `templates export` | YAML for `kubectl apply --server-side` | No |
| `components export` | YAML, or shell commands for `--format helm` | No |
| `up` | Nothing; progress goes to stderr | No |
| `guide` | This guide, as Markdown | No |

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
| 3 | zeaburctl cannot reach the cluster, or a check cannot run |

Critical wins over warning, and warning wins over error. `skipped` does not change the exit code:
read `checks` to find skipped checks.

## Other commands

| Exit code | Meaning |
|---|---|
| 0 | Done |
| 1 | Failed. The message on stderr starts with `zeaburctl:` and says why |
| 2 | Invalid command line, such as an unknown option, value or guide topic |

Errors are text on stderr. Read the message, and quote it to the person if you cannot explain it.
