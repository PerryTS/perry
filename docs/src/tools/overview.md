# Agent Tools (`perry/tools`)

`perry/tools` marks class methods as tools an external agent can call with
typed parameters: App Intents on Apple platforms and MCP on every platform.
The manifests, the runtime dispatch table, the `--mcp-server` mode and the
Swift App Intents are implemented, and a macOS or iOS app built from the
program carries its intents. A tool can opt into an
[Apple Intelligence schema](#assistant-schemas).

```typescript,no-test
import { tool, param } from "perry/tools";

class GitTools {
  @tool({
    title: "Run Git Command",
    description: "Execute any git operation on a local repository",
    category: "create",
    domain: "git",
    phrases: ["run git \\(.command) in \\(.applicationName)"],
    mcp: { description: "Execute any git command. Pass the full invocation as command." },
  })
  async runGit(
    @param({ title: "Command" }) command: string,
    @param({ title: "Repository Path", required: false }) repoPath?: string,
  ): Promise<string> {
    return `git ${command} in ${repoPath ?? "."}`;
  }
}
```

`@tool`, `@param` and `appIntent` (an alias of `tool`) are compile-time
annotations: Perry reads them while compiling and they never run, so the
class behaves as if they were absent. Their arguments must be object literals
of literal values (strings, numbers including negative ones, booleans,
`null`, arrays, objects, and `+` concatenations of strings), passed as the
only argument. `@tool` cannot set the keys the manifest generates (`id`,
`class`, `method`, `parameters`, `result`). Tool parameters must be plain
identifiers. A namespace import (`import * as tools from "perry/tools"`,
`@tools.tool(...)`) works as well.

## Calling a tool

Each `@tool` method registers with the program's dispatch table when its
class is defined, the moment a decorator would run. The class must be declared
at module level; a `@tool` on a class inside a function fails the build. The
tool's id is `<Class>.<method>`, as in the manifest.

`dispatch(id, argsJson)` from `perry/tools` calls a tool with a JSON object of
named arguments and returns a promise of its result:

```typescript,no-test
import { dispatch } from "perry/tools";

const out = await dispatch("GitTools.runGit", '{"command":"status"}');
```

- An instance tool runs on a new instance, constructed with no arguments, for
  every call; a static tool runs on its class.
- Each parameter takes the own property of the same name; a missing one is
  `undefined`, including names an object inherits such as `toString`. Values are not checked against the parameter types.
- The promise rejects with the error the method throws or rejects with, an
  `Error` for an unknown id or for arguments that are not a JSON object, and a
  `SyntaxError` for malformed JSON.

Hosts call the same table through C:

```c
char *perry_intent_dispatch(const char *id, const char *args_json);
void perry_intent_free(char *json);
```

`perry_intent_dispatch` returns `{"result": <JSON>}` or
`{"error": "<String(error)>"}`; a result JSON cannot represent (`undefined`)
is `null`. Free the string with `perry_intent_free`.

- The host must call it on the thread that runs the program: the heap and the
  event loop belong to that thread, and a call from any other thread is
  undefined behavior.
- It drives the event loop until an async result settles. When nothing is
  left that could settle it (no timers, I/O or other pending work), it returns
  `{"error": "Error: the tool's promise can never settle"}`; while other work
  stays pending, such as an interval timer, it keeps waiting and does not
  return.
- A program that declares a `@tool` method exports both symbols from its
  executable on macOS and Linux, so a host can resolve them with `dlsym`; a
  program without one exports neither.

## Serving MCP

A program with `@tool` methods is an MCP server over stdio when launched with
`--mcp-server`, which is how an MCP client such as Claude Desktop starts it:

```json
{ "mcpServers": { "git": { "command": "/path/to/app", "args": ["--mcp-server"] } } }
```

- The program runs as usual first: its top-level code, then its event loop.
  It reads `--mcp-server` in `process.argv` like any other argument and may
  skip work it does not need as a server.
- Before any module initializes, the program's own writes to stdout are sent
  to stderr; stdout carries only the protocol.
- Once the event loop drains, the binary answers newline-delimited JSON-RPC
  on stdin until stdin closes, then exits as usual. The event loop keeps
  running between messages, so timers and callbacks a tool schedules run
  during the session.
- `initialize` answers with the client's protocol version when it is
  `2025-06-18`, `2025-03-26` or `2024-11-05`, else with `2025-06-18`, and
  declares the `tools` capability. `ping` answers `{}`.
- `tools/list` returns the entries of `--intents-format mcp`; a tool whose
  MCP name is invalid there is not served.
- `tools/call` runs the tool through the dispatch table. A string result is
  the text content as is, any other result is its JSON, and an error is the
  text content with `isError: true`. An unknown tool name is the JSON-RPC
  error `-32602`, a message that is not a request object `-32600`.

`--mcp-server` is available on macOS and Linux; elsewhere the program prints
an error and exits with status 2.

## The manifest

`perry compile app.ts --emit-intents intents.json` writes one entry per
`@tool` method:

```json
{
  "perry_intents": "1.0",
  "intents": [
    {
      "id": "GitTools.runGit",
      "class": "GitTools",
      "method": "runGit",
      "title": "Run Git Command",
      "description": "Execute any git operation on a local repository",
      "category": "create",
      "domain": "git",
      "phrases": ["run git \\(.command) in \\(.applicationName)"],
      "mcp": { "description": "Execute any git command. Pass the full invocation as command." },
      "parameters": [
        { "name": "command", "title": "Command", "type": "string", "required": true },
        { "name": "repoPath", "title": "Repository Path", "type": "string", "required": false }
      ],
      "result": { "type": "string" }
    }
  ]
}
```

- Every other field of the `@tool` literal is copied verbatim, so platform
  overrides such as `apple` and `mcp` travel with the entry.
- `type` comes from the TypeScript annotation: `string`, `number`,
  `integer`, `boolean`, `array`, `object`, `void`, or `any` for anything
  else. A `Promise<T>` result reports `T`; an optional `T | undefined`
  reports `T`.
- A parameter is required unless it is optional (`x?`), has a default, or
  its `@param` says `required: false`.

## Other formats

`--intents-format` picks what `--emit-intents` writes; the default is
`json`, the manifest above.

`--intents-format mcp` writes an MCP `tools/list` result. Each tool is named
`<Class>-<method>`; a name longer than 64 characters, with characters outside
`[A-Za-z0-9_-]`, or shared by two tools fails the build. A tool takes its
`title` and `description` from its `mcp` object when present and from the top
level otherwise; values that are not strings are left out. Parameters are
described as JSON Schema: a parameter of type `any` or `void` has no `type`,
and one whose type admits `null` (`string | null`) gets `["string", "null"]`.
Fields other than `title` and `description` (`phrases`, `domain`, `category`,
`apple`) are left out.

```json
{
  "tools": [
    {
      "name": "GitTools-runGit",
      "title": "Run Git Command",
      "description": "Execute any git command. Pass the full invocation as command.",
      "inputSchema": {
        "type": "object",
        "properties": {
          "command": { "type": "string", "title": "Command" },
          "repoPath": { "type": "string", "title": "Repository Path" }
        },
        "required": ["command"]
      }
    }
  ]
}
```

`--intents-format markdown` writes human-readable documentation: one section
per tool with its id, result type, description and a parameter table. Titles,
descriptions and table cells are written on one line (line breaks become
spaces), and a description starting with `#` is escaped, so each tool stays
one section.

## App Intents

A program with tools built as an app bundle, a `perry/ui` app on macOS or any
`--target ios` / `--target ios-simulator` build, compiles its intents into the
app: `swiftc` builds them into the executable and `appintentsmetadataprocessor`
writes the `Metadata.appintents` the system reads to list them into the
bundle's resources, before the bundle is signed. Both come from Xcode. A tool
the rules below reject, which fails `--intents-format swift` (the JSON format
accepts it), leaves the app without intents and prints a warning. An app built
on a host other than macOS, or linked as a library through
`PERRY_EXTRA_LINK_ARGS`, gets no intents.

`--intents-format swift` writes the same Swift source, one `AppIntent` per
tool (iOS 16, macOS 13), for an app Perry does not bundle. Add it to the app
target that links the program, for example an Xcode project linking
`--output-type staticlib`:

```sh
perry compile app.ts --output-type staticlib -o libapp.a \
  --emit-intents Intents.swift --intents-format swift
```

- `GitTools.runGit` becomes `GitToolsRunGitIntent`. A class or method name
  that is not ASCII, or two tools with the same intent name, fail the build.
- The intent's `title` and `description` come from the tool's `apple` object
  when present and from the top level otherwise; the intent title falls back
  to the method name.
- Parameters of type `string`, `number`, `integer` and `boolean` become
  `String`, `Double`, `Int` and `Bool` parameters, optional when the tool's
  parameter is not required; any other parameter type fails the build, and
  so does a parameter named `perform` or containing `$`.
- A `string`, `number`, `integer` or `boolean` result is returned with the
  same Swift type, optional when the result type admits `null` or `undefined`
  (`string | null`), a `void` result returns nothing, and any other result is
  returned as its JSON text. An error the tool throws is thrown as
  `PerryToolError`, whose `message` is the error's text.
- `perform()` runs on the main actor and calls `perry_intent_dispatch`, so the
  program must run on the main thread, as it does in a Perry app. The host
  calls `perry_module_init` before the first intent runs.
- A tool's `phrases` become an `AppShortcutsProvider`. Apple requires the
  app's name in each phrase and accepts only entity or enum parameters there,
  so a phrase is kept only when its one interpolation is
  `\(.applicationName)`. More than ten tools with phrases fail the build.
- `category` and `domain` are not used.

### Assistant schemas

`apple.schema` declares that a tool does what one of Apple's assistant schemas
describes, so Siri and Apple Intelligence can route a matching request to it.
Its intent is emitted as `@AppIntent(schema: ...)`:

```typescript,no-test
class Notes {
  @tool({ title: "Find Notes", apple: { schema: "system.search" } })
  static find(@param({ title: "Query" }) query: string): void {
    showResults(query);
  }
}
```

| Schema | Parameters |
| --- | --- |
| `system.search` | exactly one, a required `string` of any name: the search term |
| `camera.switchDevice` | none required |
| `camera.stopCapture` | none required |
| `journal.createAudioEntry` | none required |

- Any other schema, or parameters that do not fit the table, fails the build on
  every target. Apple's other schemas require entity and enum types that a
  tool's parameters cannot express.
- The intent exists from iOS 18, macOS 15 and visionOS 2; older systems do not
  list the tool, and watchOS and tvOS have no schemas. The program's other
  intents keep their own minimum versions. Compiling the Swift source needs
  Xcode 26 or later, whose SDKs have that macro.
- A tool with a schema cannot have `phrases`, because App Shortcuts are
  declared for the older systems too. Set `apple: { phrases: [] }` to keep
  top-level `phrases` for the manifest only.
- `system.search` opens the app before it runs the tool.
