import { inspect } from "node:util";

// `Error.captureStackTrace` replaces the stack; the message stays in it.
class HttpError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
    Error.captureStackTrace(this, HttpError);
  }
}
class Renamed extends Error {
  constructor(message: string) {
    super(message);
    this.name = "RenamedError";
    Error.captureStackTrace(this);
  }
}
const plain = new Error("plain message");
Error.captureStackTrace(plain);

for (const error of [new HttpError(404, "page not found"), new Renamed("is down"), plain]) {
  const text = inspect(error);
  console.log(text.includes(error.message), /stack: /.test(text));
}
console.log(inspect(new HttpError(500, "failed")).includes("status: 500"));
