// `@tool` methods register with the dispatch table as their class is defined;
// `dispatch` calls one by id with JSON arguments, async or static, and
// rejects for a thrown error, an unknown id or malformed arguments.
import { tool, param, dispatch } from "perry/tools";

class GitTools {
  prefix = "git";

  @tool({ title: "Run Git Command", description: "Execute any git operation" })
  async runGit(
    @param({ title: "Command" }) command: string,
    @param({ title: "Repository Path", required: false }) repoPath?: string,
  ): Promise<string> {
    await new Promise((r) => setTimeout(r, 1));
    return `${this.prefix} ${command} in ${repoPath ?? "."}`;
  }

  @tool({ title: "Add" })
  static add(a: number, b: number): { sum: number } {
    return { sum: a + b };
  }

  @tool({ title: "Fail" })
  fail(): string {
    throw new Error("boom");
  }
}

async function show(id: string, args: string) {
  try {
    console.log(id, "->", JSON.stringify(await dispatch(id, args)));
  } catch (e) {
    console.log(id, "-> error:", String(e));
  }
}

await show("GitTools.runGit", '{"command":"status","repoPath":"/repo"}');
await show("GitTools.runGit", '{"command":"log"}');
await show("GitTools.add", '{"a":2,"b":3}');
await show("GitTools.fail", "{}");
await show("GitTools.nope", "{}");
await show("GitTools.add", "[1,2]");
await show("GitTools.add", "{bad");
