# Vendored actions

Perry's workflows run the copies in this directory and call no third-party
action. `pins.json` records, for each copy, the upstream repository, the
selected tag and the commit it is based on; each copy repeats that commit in its
`.upstream-sha`.

- `pnpm run actions:check` fails when a tag has moved past its pin or a copy is
  based on another commit.
- `pnpm run actions:update` moves the pins to the current tags and prints the
  upstream comparison for each one that moved. It never edits a copy: review
  the comparison, adapt the copy, then update its `.upstream-sha`.
