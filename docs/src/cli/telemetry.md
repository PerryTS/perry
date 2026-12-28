# Privacy and telemetry

The `perry` command can send anonymous statistics about its use. It sends nothing until you agree. Programs that
you compile never send anything to Perry.

**When you use Perry in a terminal for the first time, it asks. Just pressing Enter means yes.**

To turn it off, or to never be asked, set `PERRY_NO_TELEMETRY=1`, or write in `~/.perry/config.toml`:

```toml
[telemetry]
enabled = false
```

Nothing is sent in CI (`CI=true`).

## What is sent

If you said yes, the commands `compile`, `init` and `publish` send: the name of the command, your operating
system, the version of Perry, whether it worked, and a random number that stands for your installation.

There is a second kind, for code that Perry cannot compile. It exists only if the first is on, and it asks each
time. Its setting is `compatibility_reports` in the same section:

| Value | Meaning |
|---|---|
| `"ask"` | Default: ask before a report is sent. |
| `"on"` | Send without asking. |
| `"off"` | Never. |

Such a report has the kind of the error, the feature or Node function, the system, and the piece of code with
its names, texts and numbers replaced, at most 200 characters:

```text
let <id1> = await <id2>();
```

It does not have your source code, file names, project name, environment variables or list of packages. The same
report is sent at most once in 30 days.

```bash
perry doctor                          # what is turned on
perry doctor --show-pending-reports   # the reports that wait
perry doctor --clear-report-cache     # forget which were sent
```
