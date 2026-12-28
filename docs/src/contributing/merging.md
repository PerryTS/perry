# Landing pull requests

For the maintainer, or the agent, that audits and lands the open pull requests of
PerryTS/perry. To land one pull request, audit it as below and merge it. To land many,
build a **train**: one branch with all of them, checked once and merged once.

```bash
git fetch origin main
git checkout -B train origin/main
git fetch origin refs/pull/<n>/head:pr-<n> --force    # for each pull request
git cherry-pick origin/main..pr-<n>
./scripts/run_lint_gates.sh                           # then the build and the tests
git push -u origin train                              # open the train's own pull request
gh pr merge <train-pr> --rebase                       # keeps each author's commits
git fetch origin main && git diff origin/main train --stat   # must print nothing
```

The rules every change follows are in
[AGENTS.md](https://github.com/PerryTS/perry/blob/main/AGENTS.md); this page does not
repeat them. What CI runs, and when, is in [CI tiers](../testing/ci-tiers.md).

## Before you start

- Work in a worktree of your own with its own target directory.
- Do not use `git stash`, `git reset --hard` or a broad `git clean`: the stash is shared
  by every worktree, and other sessions have unsaved work.
- Leave drafts out. A draft can become ready at any time, so look again before you push.

## Audit one pull request

Read the diff, not the description. Look for these, most frequent first:

1. **A test that does not reach its subject.** It must prove that the subject ran: a
   counter moved, objects were copied, the case started in the proven state.
2. **An analysis that fails in the unsafe direction.** An input it does not know must
   count as unsafe. A `_ => {}` arm that also stops the walk into the children is the
   usual hole.
3. **A test that searches the source for a string.** It warns about a change of words; it
   does not prove that the mechanism works.
4. **A heap pointer in a Rust local across a call that allocates.** Use
   `with_{mut,const}_ptr`, or `across_{mut,const,nanbox}` when the callee can collect. An
   empty closure in `across_nanbox` satisfies the counter and fixes nothing. See
   [the rooting invariant](../internals/gc-rooting-invariant.md).
5. **A stricter contract on a published `extern "C"` symbol.** It breaks native libraries
   that still compile. Add a second symbol.
6. **Platform differences.** Signatures in `libc` differ, and so do valid addresses: use
   `is_above_handle_band`, not a fixed number.

**Hold** a pull request when its failure would be silent and its tests only cover the
mechanics, such as a server that would accept connections and never answer. Say which
evidence would release it. Do not hold for style or for work that can follow.

## Build the train

- Fetch every head again just before you build the train. Authors push after the audit.
  Compare `git rev-list --count origin/main..pr-<n>` with the number of commits in the
  pull request.
- Pick the range, not the last commit.
- A clean `git merge-tree` does not promise a clean cherry-pick.
- Put your own fixes in their own commits. First check whether the author pushed one.

Resolve conflicts in Rust by hand:

| Conflict in | Resolution |
|---|---|
| Lists of entries, such as allowlists and JSON registries | Join both and sort |
| Ordinary code | Keep both sides; never remove a repeated `}` |
| Alternatives of a match arm (`A \| B =>`) | Join by hand |
| The middle of a struct literal | Take one side whole |
| Generated API docs | Run `scripts/regen_api_docs.sh` |

## Check the train

Run the cheap checks first:

```bash
cargo fmt --all -- --check
python3 scripts/check/lock_no_downgrade.py --vs origin/main
python3 scripts/check/native_export_collisions.py --no-raise-vs origin/main
./scripts/run_lint_gates.sh
```

Then the release build with the `*-static` crates, the runtime and stdlib tests, and each
integration suite the train touches. [Building from Source](building.md) has the
commands.

- Set `PERRY_WORKSPACE_ROOT` when the target directory is outside the worktree.
  Otherwise the tests of `crates/perry/tests/` link an installed library, and all of them
  fail with "runtime library does not match this Perry compiler".
- Run one build at a time. Two of them wait for the same lock.

## After the merge

- The last `git diff` of the first example must be empty. If it is not, `main` is not
  what you checked.
- To see whether a pull request arrived complete, use
  `git cherry -v origin/main pr-<n>`. A line with `+` is a commit `main` may not have:
  confirm it with a diff, because a train can change where commits begin and end.
  `git rev-list` does not work here, since a rebase merge gives every commit a new hash.
- Close each original with a link to the train. GitHub closes one issue for each
  `Closes #N`, so write one for every issue.
- Build again at the merged commit before you test further. The runtime check compares
  commits, not content.
- On macOS, delete a signed binary before you copy a new one to the same path. The system
  kills a binary that was overwritten.

Report which checks ran and what you held, with the reason. Call a failure "already on
main" only after you saw it on the merge base.
