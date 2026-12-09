import { createServer } from "node:http";

function check(label: string, options: any) {
  try {
    createServer(options);
    console.log(label, "ok");
  } catch (error: any) {
    console.log(label, error instanceof RangeError, error instanceof TypeError, error.name, error.code, error.message);
  }
}

check("null", null);
check("number", 1);
check("max header", { maxHeaderSize: -1 });
check("insecure parser", { insecureHTTPParser: "yes" });
check("join duplicates", { joinDuplicateHeaders: 1 });
check("require host", { requireHostHeader: 1 });
check("request timeout", { requestTimeout: -1 });
check("timeout relation", { requestTimeout: 10, headersTimeout: 11 });
check("upgrade callback", { shouldUpgradeCallback: true });

// Accessor effects stop at the first failed validation. Reading all fields
// into a temporary record before validating would reach the last getter.
const reads: string[] = [];
check("short circuit", Object.create({
  get requestTimeout() { reads.push("requestTimeout"); return 10; },
  get headersTimeout() { reads.push("headersTimeout"); return 11; },
  get keepAliveTimeout() { reads.push("keepAliveTimeout"); return 12; },
}));
console.log("validation reads", reads.join(","));

check("parser mode", { httpValidation: "unknown" });
check("parser mode conflict", { insecureHTTPParser: false, httpValidation: "strict" });
// The 128-unit slice splits the astral character after its high surrogate.
try {
  createServer({ httpValidation: "x".repeat(126) + "😀" } as any);
} catch (error: any) {
  const inspected = error.message.split(". Received ")[1];
  console.log("parser mode long", error.code, inspected.length,
    inspected.charCodeAt(127), inspected.slice(128));
}
