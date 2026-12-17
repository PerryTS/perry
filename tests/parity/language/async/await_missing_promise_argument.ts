async function main() {
  const resolved = await Promise.resolve();
  const chained = await Promise.resolve().then(value => typeof value);
  console.log(typeof resolved, chained);
  try {
    await Promise.reject();
  } catch (reason) {
    console.log(typeof reason);
  }
}
main();
