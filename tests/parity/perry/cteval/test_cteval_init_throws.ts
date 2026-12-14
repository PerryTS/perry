async function main() {
  try {
    await import("./fixtures/throws.ts");
    console.log("no throw");
  } catch (e) {
    console.log("caught", (e as Error).name);
  }
}
main();
