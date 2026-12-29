# Updates of Perry

Perry looks once a day whether there is a newer version and prints one line if there is. It installs nothing by
itself. To install the newest version:

```bash
perry update
```

If you installed Perry with npm, Homebrew, apt or winget, update it there; Perry tells you the command. For the
updates of your own programs, see [Updates in your apps](../updater/overview.md).

## Turn the line off

Set `PERRY_NO_UPDATE_CHECK=1`. `NO_UPDATE_NOTIFIER`, which many tools know, works as well. Perry also stays silent in
CI, when stderr is not a terminal, and when you ask for output for machines with `--format`.

The question contains only the version of Perry and your system. It has nothing to do with
[telemetry](telemetry.md).

## Settings

They are in `~/.perry/config.toml`:

```toml
[update]
mode = "notify"
```

| `mode` | What Perry does |
|---|---|
| `off` | Nothing. |
| `notify` | Prints a line. The default. |
| `prompt` | Also asks whether to install, or to skip this version. |
| `auto` | Installs after a command that worked, without asking. |

`perry update --mode auto` writes this for you, and `PERRY_UPDATE_MODE` counts more than the file. `prompt` and
`auto` only print the line if the command failed, if a package manager installed Perry, or if you may not write to
its folder.

| Setting | Default | Meaning |
|---|---|---|
| `check_interval_hours` | `24` | How often to ask. |
| `notify_interval_hours` | `0` | Hours between two lines about the same version. `0`: at every command. |
| `prompt_default` | `false` | What Enter means in `prompt`. |
| `min_age_hours` | `24` with `auto` | How old a version must be before `auto` installs it. A version without a date is not installed. `0` turns this off. |
| `skip_version` | | A version not to mention. |
| `source` | | Where to ask, see below. |
| `package`, `registry` | those of Perry | For `npm` and `gh-registry`. |
| `server` | | Another address of the update server, or the address for `custom`. |

`source` is `gh-releases`, `npm`, `gh-registry` (needs `GH_TOKEN` or `GITHUB_TOKEN`) or `custom`: an `https://`
address that answers `{"version": "…"}`. Without it Perry asks its own server, or npm if it was installed from
there. The source only says which version is the newest. The program itself always comes from Perry's
releases, and its signature is checked.
