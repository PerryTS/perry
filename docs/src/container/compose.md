# Stacks of containers

`perry/compose` starts several containers that belong together, in the right order. The description is an
object with the same fields as a [Compose file](https://github.com/compose-spec/compose-spec); no
`docker-compose` program is needed.

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:compose-up-simple}}
```

`up` gives a number that stands for the stack. Pass it to the other functions.

## A database and an app

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:compose-up-multi}}
```

- `depends_on` with `service_healthy` starts `api` only when the health check of `db` succeeds. The other
  conditions are `service_started` and `service_completed_successfully`.
- The database has no `ports` and sits on an `internal` network, so nothing outside can reach it.
- The named volume keeps the data when the containers are replaced.

`up` returns when every service is started, not when it is ready. If you must wait for that, ask the service
in a loop, for example with `exec`.

If a service does not start, `up` removes everything that it had created and rejects with
`Service '<name>' failed to start: <reason>`.

## Take it down

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:compose-down}}
```

**Volumes stay unless you ask for `volumes: true`.** `removeOrphans: true` also removes containers of the same
project whose service is no longer described. A stack can be taken down once: afterwards its number is not
valid.

When your program is stopped with Ctrl-C it takes its stacks down and keeps the volumes. When it ends by
itself, the containers go on running. To remove them later from another run, use
`downByProject(name)` of [`perry/container`](overview.md).

## Look at it and change it

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:compose-ops}}
```

`ps`, `logs` and `exec` give a JSON text, and `config` a YAML text. Services are named by their key, such as
`"db"`.

Calling `up` again with the same description starts only what is missing. It does **not** notice a changed
image or variable: call `down` and then `up`.

## The fields

At the top: `name`, `services`, `networks`, `volumes`. Set `name` if more than one stack can run on the
machine: networks and volumes are called `<name>_<key>`, and without a name every stack is `perry-stack`.

A service can have:

| Field | Meaning |
|---|---|
| `image` or `build` | An image, or `{ context, dockerfile, args, labels, target, network }`. |
| `container_name` | A fixed name instead of a made-up one. |
| `ports` | `"8080:80"`, `"8080:80/udp"`, `"127.0.0.1:8080:80"` (only this machine), `"3000-3010:3000-3010"`. |
| `environment` | An object, or a list of `KEY=value`. |
| `volumes` | `"name:/path"` or `"./folder:/path:ro"`. |
| `networks`, `depends_on` | |
| `restart` | `no`, `always`, `on-failure` or `unless-stopped`. |
| `command`, `entrypoint`, `working_dir`, `labels` | |
| `healthcheck` | `{ test, interval, timeout, retries, start_period, disable }`; times are texts such as `"5s"`. |
| `user`, `read_only`, `privileged`, `cap_add`, `cap_drop`, `security_opt` | See [Container security](security.md). |

Texts may contain `${VAR}` and `${VAR:-default}`; Perry fills them from the environment:

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:env-interpolation}}
```

## Networks {#networks}

Services on the same network find each other by their key: `postgres://user:pw@db:5432/app`. On
`apple/container` that does not work; there, set `container_name` and use that name:

```typescript
{{#include ../../examples/stdlib/container/snippets.ts:container-name-dns}}
```

A network can have `driver` (`bridge` by default), `internal`, `driver_opts`, `labels`, `name` and `external`.
With `internal: true` its containers reach only each other. With `external: true` the network must exist
already, and `down` leaves it alone.

## Volumes {#volumes}

Declare each named volume at the top, with `driver`, `name` or `external`:

```typescript,no-test
volumes: {
  pgdata: { driver: "local" },
  shared: { external: true, name: "team-cache" },   // must exist; never removed
}
```

If a service makes a password or key at its first start, keep that secret somewhere and use the same one next
time. The data in the volume was written with the old one.

There is no function to look into a volume or to copy it. Use the program of your runtime, such as
`docker volume inspect`, or start a container that packs the files.
