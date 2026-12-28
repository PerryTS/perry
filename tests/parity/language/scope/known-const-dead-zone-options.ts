// The compiler knows the literal that a `const` holds and uses its values
// without the variable. The read still happens: it throws until the declaration
// has run.
const attempt = (name: string, run: () => unknown): void => {
  try {
    console.log(name, String(run()));
  } catch (error) {
    console.log(name, (error as Error).name, (error as Error).message);
  }
};
function headers(op: number): string | null {
  switch (op) {
    case 0:
      const INIT = { accept: "text/plain" };
      return new Headers(INIT).get("accept");
    default:
      return new Headers(INIT).get("accept");
  }
}
function response(op: number): number {
  switch (op) {
    case 0:
      const INIT = { status: 201 };
      return new Response("created", INIT).status;
    default:
      return new Response("created", INIT).status;
  }
}
function fallThrough(op: number): string | null {
  switch (op) {
    case 0:
      const INIT = { accept: "text/html" };
    default:
      return new Headers(INIT).get("accept");
  }
}
for (const op of [0, 1]) {
  attempt(`headers ${op}`, () => headers(op));
  attempt(`response ${op}`, () => response(op));
  attempt(`fall through ${op}`, () => fallThrough(op));
}
export {};
