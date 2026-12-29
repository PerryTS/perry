# Container security

A container has more rights than most programs need. Take them away with these fields, which work in
`run` and `create` and, where noted, in a [stack](compose.md).

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:run-secure}}
```

Start like this and give back only what the program misses.

| Field | What it does |
|---|---|
| `read_only: true` | The files of the image cannot be changed. Mount a volume where the program must write. |
| `user: "nobody"` | Does not run as root. If the image has no such user, write `"65534:65534"`. |
| `cap_drop: ["ALL"]`, `cap_add: [...]` | Takes the Linux capabilities away and gives single ones back, such as `NET_BIND_SERVICE` for a port below 1024. |
| `seccomp: "default"` | The list of allowed system calls: the default one of the runtime, or the path of a file. |
| `no_new_privileges: true` | A program inside cannot gain more rights. |
| `privileged: true` | **Gives almost every right on the machine.** Avoid it. |

In a stack, write the last two limits as `security_opt: ["seccomp=default", "no-new-privileges"]`.

**`apple/container` has no `seccomp`, `no_new_privileges`, `privileged` or `internal` networks.** The container
then starts without them, see [Differences](overview.md#differences).

More things that help: no `ports` for a service that only other services use, an `internal` network for the
database, and `127.0.0.1:` in front of a port that only this machine needs. There are no fields to limit memory
or processor time.

## Image signatures {#signatures}

`PERRY_CONTAINER_VERIFY_IMAGES=1` demands verified images. Perry then checks every image with `cosign`, which must
be installed: in `run`, `create` and `pullImage`, and every image of a [stack](compose.md) and of a group from
`perry/workloads`. An image that fails is refused, and of a stack or group with such an image nothing starts.

- The container starts from the digest that was checked, not from the tag.
- An image that is built here has no signature, so `build` and services with `build:` are refused.
- `start` refuses a container that was created without the check.

The check is off when the variable is not set, or is `0`. A word that Perry does not know, such as `warn`, is an error.

It accepts only images that [Chainguard](https://images.chainguard.dev/) has signed (`cgr.dev/chainguard/…`).
You cannot name another signer, so with this setting your own images are refused.

## Groups with different trust: `perry/workloads` {#workloads}

`perry/workloads` starts a group of containers and gives each one a level:

```typescript,no-test
import { graph, runGraph, runtime, policy } from "perry/workloads";

await runGraph(graph("my-app", {
  db:      { image: "postgres:16-alpine", runtime: runtime.oci(), policy: policy.default() },
  proxy:   { image: "myapp/proxy", runtime: runtime.oci(), policy: policy.hardened() },
  scripts: { image: "myapp/sandbox", runtime: runtime.microvm(), policy: policy.untrusted() },
}));
```

| Level | No network | Read-only files | `seccomp` | Virtual machine |
|---|---|---|---|---|
| `default()` | | | | |
| `isolated()` | yes | | | |
| `hardened()` | | yes | yes | |
| `untrusted()` | yes | yes | yes | required |

If the runtime has no virtual machines, `untrusted()` fails with `BackendNotAvailable`.
`PERRY_ALLOW_UNTRUSTED_SHARED_KERNEL=1` lets it start anyway; do not set it for code that you do not trust.
