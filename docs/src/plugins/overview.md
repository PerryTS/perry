# Plugins

A plugin is a Perry program that another Perry program loads while it runs. Use one to let others
extend your program without building it again. **Plugins work on Linux only.** On macOS and Windows a
program cannot load one, and WASI has no plugins. If you know all extensions when you build, import
them as normal modules instead.

A plugin runs with all the rights of your program. To run code that you do not trust, use
[WebAssembly components](../native-libraries/components.md).

## Write a plugin

A plugin exports `activate`, which Perry calls when the plugin is loaded, and it may export
`deactivate`:

```typescript
{{#include ../../examples/plugins/plugin_snippets.ts:counter-plugin}}
```

```bash
perry compile counter-plugin.ts --output-type dylib -o counter-plugin.so
```

## Load it

```typescript,no-test
import { loadPlugin, unloadPlugin, emitHook, invokeTool } from "perry/plugin"

const id = loadPlugin("./counter-plugin.so")
if (id === 0) process.exit(1)   // the reason is on stderr

const request = emitHook("onRequest", { path: "/" })
console.log(invokeTool("getCount", {}))
unloadPlugin(id)
```

Compile the program and its plugins with the same version of Perry.

**A plugin can register things only while `activate` runs.** A later call of `registerHook`,
`registerTool`, `on`, `unregisterHook` or the like does nothing. When a plugin is unloaded, Perry
removes everything that it registered.

## Hooks

`emitHook(name, value)` passes a value through all functions registered for that name and returns the
result:

```typescript
{{#include ../../examples/plugins/plugin_snippets.ts:hook-filter}}
```

`registerHook` uses priority 10 and mode 0. `registerHookEx` sets both. Lower numbers run first.

| Mode | What happens with the result of the function |
|---|---|
| 0, filter | It goes to the next function; `undefined` keeps the value as it was |
| 1, action | It is ignored |
| 2, waterfall | The first result other than `undefined` ends the hook |

```typescript
{{#include ../../examples/plugins/plugin_snippets.ts:hook-priority}}
```

## Tools

A tool is a function that the program calls by name. `invokeTool` returns `undefined` if there is no
tool of that name.

```typescript
{{#include ../../examples/plugins/plugin_snippets.ts:register-tool}}
```

## Events

An event goes to every plugin that listens, and has no result. Both sides can send one, the program
with `emitEvent` and a plugin with `api.emit`:

```typescript
{{#include ../../examples/plugins/plugin_snippets.ts:on-event}}
```

```typescript
{{#include ../../examples/plugins/host_snippets.ts:emit-event}}
```

## Settings

The program sets values with `setPluginConfig(key, value)`, and a plugin reads them with
`api.getConfig(key)`. Set them before you load the plugin if `activate` needs them.

## All functions

| In the program | What it does |
|---|---|
| `loadPlugin(path)` | Loads a plugin and returns its number, or 0 |
| `unloadPlugin(id)` | Calls `deactivate` and removes the plugin |
| `discoverPlugins(dir)` | Paths of the shared libraries in a directory |
| `emitHook`, `emitEvent`, `invokeTool` | See above |
| `setPluginConfig(key, value)` | Sets a value for the plugins |
| `listPlugins()`, `listHooks()`, `listTools()`, `pluginCount()` | What is loaded and registered |
| `initPlugins()` | Not needed |

| `api` in a plugin | What it does |
|---|---|
| `setMetadata(name, version, description)` | What `listPlugins` shows |
| `registerHook`, `registerHookEx`, `registerTool`, `on` | See above |
| `emit(event, data)`, `getConfig(key)` | See above |
| `log(level, message)` | Writes to stderr; levels 0 to 3 are debug, info, warning and error |
| `unregisterHook`, `unregisterTool`, `off` | Remove a function again. The hook and `off` need the same function object |
| `registerService`, `registerRoute` | Not supported: nothing starts the service or serves the route |
