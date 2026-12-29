# Agent tools

`perry/tools` lets an assistant or agent call methods of your program. On macOS and Linux the program can be an MCP
server, for example for Claude Desktop. An app for macOS or iOS can offer the same methods to Siri and
Shortcuts, as App Intents.

```typescript,no-test
import { tool, param } from "perry/tools";

class GitTools {
  @tool({ title: "Run Git Command", description: "Execute any git operation on a local repository" })
  async runGit(
    @param({ title: "Command" }) command: string,
    @param({ title: "Repository Path", required: false }) repoPath?: string,
  ): Promise<string> {
    return `git ${command} in ${repoPath ?? "."}`;
  }
}
```

The class must stand at the top level of the file. Perry reads `@tool` and `@param` while it compiles, so their
argument must be an object of fixed values, without variables. A tool is called `<Class>.<method>`, here
`GitTools.runGit`. A method that is not `static` gets a new object for each call, made without arguments.

**Perry does not check the values that the agent sends against the types.** Check them yourself before you use them
for a file name or a command.

## As an MCP server {#mcp}

Start the program with `--mcp-server`. In the settings of an MCP client:

```json
{ "mcpServers": { "git": { "command": "/path/to/app", "args": ["--mcp-server"] } } }
```

The program first runs as usual. When it has nothing more to do, it answers requests on stdin until stdin closes.
Because stdout belongs to the protocol, `console.log` writes to stderr. If the method throws, the agent gets
the text of the error.

This works on macOS and Linux only. Elsewhere the program prints an error and ends with status 2.

To give agents a different title or description, add `mcp: { title, description }` to `@tool`.

## As App Intents on Apple systems {#app-intents}

A `perry/ui` app for macOS, or any app for iOS, contains its tools as App Intents. You must build it on a Mac with
Xcode. If a tool breaks one of these rules, the app is built without intents and Perry prints a warning:

- Parameters are `string`, `number`, `boolean` or whole numbers. Any other type is not possible.
- Class and method names use plain English letters.
- At most ten tools have `phrases`.

`apple: { title, description }` changes the texts for Apple systems. `phrases` are sentences for Siri. Each must
contain the name of the app and no other placeholder:

```typescript,no-test
@tool({ title: "Sync Notes", phrases: ["Sync \\(.applicationName)"] })
```

### Schemas for Apple Intelligence {#assistant-schemas}

`apple: { schema: "…" }` says that the tool does something that Siri knows already:

| Schema | Parameters |
|---|---|
| `system.search` | exactly one required text: what to search. It opens the app first. |
| `camera.switchDevice`, `camera.stopCapture`, `journal.createAudioEntry` | none required |

Other schemas stop the build. The tool appears from iOS 18, macOS 15 and visionOS 2, not on watchOS and tvOS. It
cannot have `phrases`, and needs Xcode 26 or later.

## Call a tool yourself

```typescript,no-test
import { dispatch } from "perry/tools";

const out = await dispatch("GitTools.runGit", '{"command":"status"}');
```

The second argument is a JSON text. The promise fails if the tool does not exist, if the JSON is wrong, or if the
method throws.

A host program written in another language can do the same through C, on macOS and Linux:

```c
char *perry_intent_dispatch(const char *id, const char *args_json);
void perry_intent_free(char *json);
```

It returns `{"result": …}` or `{"error": "…"}`. Free the text with `perry_intent_free`. Call it only on the thread
that runs the program. It waits until the method is done, and never returns while something else, such as an
interval, keeps the program busy and the method does not finish.

## Write the list of tools to a file {#manifest}

```bash
perry compile app.ts --emit-intents tools.json --intents-format mcp
```

| `--intents-format` | Content |
|---|---|
| `json` | Default: all tools with everything that you wrote in `@tool`. |
| `mcp` | The answer to `tools/list` of MCP. The names are `GitTools-runGit`, at most 64 characters. |
| `markdown` | A page to read. |
| `swift` | The Swift source of the App Intents, for an Xcode project of your own that links the program. |

With `swift`, the host must call `perry_module_init` before the first intent runs.
