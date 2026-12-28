// An application's start: several modules with classes and registries, an
// async main over argv, events, a dynamic import on demand, an error that is
// caught, and a short wait on the event loop before it exits.
// Run as `start_app.ts --version` and `start_app.ts run`.
import { Session, Provider, providers, Level, Entity } from "./start_app_model.ts";
import { bus, newId, digest, endpoint, encoder, clamp, HttpError, hasFetch, startedAt } from "./start_app_util.ts";

const VERSION = "0.9.1";

async function run(session: Session): Promise<number> {
  bus.on("message", (role: string, text: string) => session.add(role, text));
  bus.emit("message", "user", "hello");
  bus.emit("message", "assistant", "hi " + newId().length);
  try {
    throw new HttpError(503, "unavailable");
  } catch (e) {
    if (!(e instanceof HttpError)) throw e;
    session.add("system", `retry after ${e.status}`);
  }
  const { render } = await import("./start_app_late.ts");
  await new Promise<void>((resolve) => setTimeout(resolve, 20));
  console.log(render(session.messages.map((m) => `${m.role}: ${m.text}`)));
  return session.messages.length > 0 ? 0 : 1;
}

export async function main(argv: string[]): Promise<number> {
  if (argv.includes("--version")) {
    console.log(`app ${VERSION}`);
    return 0;
  }
  const level = argv.includes("-v") ? Level.Verbose : Level.Normal;
  const session = new Session("start").tag("corpus");
  const summary = [...providers.values()].map((p: Provider) => p.summary()).join("; ");
  const info = { level, summary, id: digest(summary), url: endpoint("https://example.invalid/api/", "v1/chat"), bytes: encoder.encode(summary).length, width: clamp(80.4, 20, 200), fetch: hasFetch, entities: Entity.count, uptime: performance.now() >= startedAt };
  if (level === Level.Verbose) console.error(JSON.stringify(info));
  return run(session);
}

main(process.argv.slice(2)).then(
  (code) => { process.exitCode = code; },
  (err) => { console.error(err); process.exitCode = 1; },
);
