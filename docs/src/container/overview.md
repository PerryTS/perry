# Containers

Your program can start and control containers itself, without a YAML file. `perry/container` works with one
container at a time; [`perry/compose`](compose.md) starts several that belong together. You need a container
runtime on the machine, such as Docker or Podman.

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:run-simple}}
```

A working example with a database and a web app is in
[`examples/container/forgejo`](https://github.com/PerryTS/perry/tree/main/examples/container/forgejo).

## Options of `run` and `create` {#options}

`run` creates and starts a container; `create` only creates it. Both give `{ id, name? }`.

| Field | Example | Meaning |
|---|---|---|
| `image` | `"alpine:3.19"` | Required. |
| `name` | `"build-helper"` | Without it the name is made up. Set it if you want to find the container later. |
| `cmd`, `entrypoint` | `["echo", "hi"]` | Replace the command of the image. |
| `env` | `{ LEVEL: "debug" }` | Environment variables. |
| `ports` | `["8080:80"]` | Host port, then container port. |
| `volumes` | `["./data:/data:ro"]` | Folder of the host or a named volume, then the place in the container. |
| `network` | `"app-net"` | |
| `labels` | `{ team: "web" }` | |
| `workdir` | `"/tmp"` | |
| `rm` | `true` | Remove the container when it ends. |

The fields that limit what a container may do are in [Container security](security.md).

## Work with containers and images

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:list-inspect}}
```

`list`, `inspect`, `logs`, `exec` and `listImages` give a JSON **text**: pass it to `JSON.parse`.

| Function | What it does |
|---|---|
| `list(all?)`, `inspect(id)` | `true` also lists stopped containers. |
| `logs(id, { tail? })`, `exec(id, cmd, { env?, workdir? })` | The text has `stdout` and `stderr`. |
| `start(id)`, `stop(id, seconds?)` | After `seconds` the container is killed. |
| `remove(id, force?)`, `removeIfExists(id, …)` | `true` removes a running container too. |
| `pullImage(ref)`, `listImages()`, `removeImage(ref, force?)` | |
| `downByProject(name, …)`, `downAll(…)` | Remove the [stacks](compose.md) that Perry started: one project, or all. |

## Which runtime is used {#runtimes}

Perry looks for a runtime at the first call and keeps the first one that answers:

| System | Order |
|---|---|
| macOS | `apple/container`, `orbstack`, `colima`, `rancher-desktop`, `lima`, `podman`, `nerdctl`, `docker` |
| Linux, Windows | `podman`, `nerdctl`, `docker` |

To choose yourself, set `PERRY_CONTAINER_BACKEND=docker`, or a list such as `podman,docker`. From the program,
do it before any other call:

```typescript,no-test
import { setBackend, setBackends, selectBackendFor } from "perry/container";

await setBackend("docker");                   // this one
// or: await setBackends(["podman", "docker"]);  the first that answers
// or: the best for this stack, without asking the machine:
const name = JSON.parse(selectBackendFor(JSON.stringify(spec)));
```

`getBackend()` gives the name in use. `getAvailableBackends()` tests every one and says why one is missing.

### Differences {#differences}

Docker and Podman support everything on these pages. The others do not:

| Feature | `apple/container` | Lima |
|---|---|---|
| Service names as host names | no: set `container_name` | yes |
| Networks with `internal: true` | **no** | yes |
| `privileged`, `seccomp`, `no_new_privileges` | **no** | yes |
| Shared IPC or process namespace, SELinux labels | **no** | yes |
| Restart rules | done by Perry | only `always` and `on-failure` |
| Health checks, image signatures | done by Perry | yes |

**A field that the runtime does not support is left out, and the container starts without it.** Perry only
writes a warning to its log; a program cannot turn that into an error. If such a field matters for your
security, choose the runtime with `setBackend`.

## Settings

| Variable | What it does |
|---|---|
| `PERRY_CONTAINER_BACKEND` | Chooses the runtime, see above. |
| `PERRY_NO_INSTALL_PROMPT=1` | Does not offer to install a runtime when there is none. |
| `PERRY_CONTAINER_VERIFY_IMAGES=1` | Checks image signatures, see [Container security](security.md#signatures). |
| `PERRY_NO_DEFAULT_SIGINT_CLEANUP=1` | Leaves stacks running when the program is stopped with Ctrl-C. |
