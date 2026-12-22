# Agent Tools (`perry/tools`)

`perry/tools` marks class methods as tools an external agent can call with
typed parameters: App Intents on Apple platforms and MCP on every platform.
Only the manifests are implemented today; the Swift App Intent codegen, the
runtime dispatch, and the `--mcp-server` mode are not yet available
([#3888](https://github.com/PerryTS/perry/issues/3888)).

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
`<Class>_<method>`, takes its `title` and `description` from its `mcp` object
when present and from the top level otherwise, and describes its parameters
as JSON Schema. A parameter of type `any` has an empty schema. Fields other
than `title` and `description` (`phrases`, `domain`, `category`, `apple`) are
left out.

```json
{
  "tools": [
    {
      "name": "GitTools_runGit",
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
per tool with its id, result type, description and a parameter table.
