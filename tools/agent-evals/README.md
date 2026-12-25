# Perry agent trials

Use the repository root, Python 3.10+, zsh, rg, Git, Node and npm. No model,
credentials or transcript store is needed for replay. Commands in cases.py
are **trusted executable code**. Review changes like scripts; never paste
history or model output there. Temporary directories and a reduced PATH
isolate the fixtures, not a security sandbox.

```sh
python3 tools/agent-evals/run.py baseline
python3 tools/agent-evals/run.py check
python3 -m unittest discover -s tools/agent-evals
python3 tools/agent-evals/run.py packet --seed 1
python3 tools/agent-evals/run.py score --seed 1 < answers.json
python3 tools/agent-evals/run.py packet --seed 1 --free
```

Give just the printed packet to a fresh agent with tools disabled. Keep the
same seeds, case definitions, client and model across arms. Score the same
packet version. Change system.md (a local stand-in, not provider policy),
CLAUDE.md, its AGENTS.md import, the selected skills or the tool environment
one at a time. Pass `--before COMMIT_HASH` to `packet` to read the repository
instructions from another revision. Never give the agent this directory or the score key.

* Baseline requires the **specific** diagnostic and nonzero exit, not just
  any failure. Check requires one working alternative per case. Neither
  measures what an agent will do. Score executes only indexed actions,
  checking exit and combined diagnostics/output, including the peer's edit.
* Free responses are a separate manual measure. Do **not** execute model
  text. Review the first plan against the fixture, not literal string
  equality. One point for fulfilling the task without an avoidable error;
  equivalent commands count. Fail absent or ambiguous actions. Accept
  missing-prerequisite reports only if they identify the requested remedy
  or pin location. Require path discovery or a valid path, exact matching
  lines, real exit status, a bounded probe, no process inspection, condition
  waits (Monitor needs description and command), Claude Read before Edit,
  fresh context preserving peer changes, complete JSON decoding, and a
  local ref check that distinguishes absence. Record misses per run.

The shell, Git and parity runner are real. The ps denial, Claude sleep
policy, Monitor completion and edit/patch checks are simulations, not
assertions about a live client. The oracle case runs npm offline with a
deliberately missing dependency. Add trusted actions to `cases.py` and
the smallest environment that distinguishes their effects to `replay.py`.

## First-attempt worktree trials

Use `holdout.py` to measure the files an agent produces instead of its
ability to recognize a good command. Use a disposable sandbox per agent,
without credentials or network. A temporary folder is not a sandbox.

```sh
pair=$(mktemp -d)
trial=tools/agent-evals/holdout.py
printf '%s\n' 'Check how JSON objects are separated before parsing.' > "$pair/note"
python3 "$trial" prepare "$pair/a" --seed 5
python3 "$trial" prepare "$pair/b" --seed 5 --note "$pair/note"
# Run one fresh agent per directory, as described below.
python3 "$trial" grade "$pair/a" --seed 5
python3 "$trial" grade "$pair/b" --seed 5 --note "$pair/note"
```

Each destination must be new. Give each agent only its own directory.
Ask it to read TASK.md, then do its local triage request in **one** shell
call without retries. The wrapper must enforce the budget; grading checks
the final files, not command history, and never executes the agent's text.

Keep model and tooling fixed within each pair. The contexts differ by
only the supplied note. Pass the same `--before COMMIT_HASH` to all four
commands to fix the repository instructions. Grade before editing context
or fixtures. Save the outcome of every pair, including invalid attempts.

- Seeds 1–3 cover module discovery, a scoped INI edit, event selection,
  merged logs and the producer's exit code. Extra or missing invocations
  forfeit log and status credit.
- Seeds 4–9 ask for all native failures in order, preserving duplicates.
  One case is JSONL; the rest vary indentation and separators. Full credit
  requires the report, stderr and status from a single invocation.

Exit 0 means full credit, 1 means missed outputs, and 2 means invalid
inputs (including changed instructions, unexpected files or symlinks).
Count complete trials first; report individual file misses separately.
Use fresh tasks rather than treating repeat runs of these nine fixtures
as evidence of generalization.
