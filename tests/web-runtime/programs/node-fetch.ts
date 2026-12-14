console.log(process.stdout.isTTY === true);
console.clear();
console.log(await (await fetch("data:,inline")).text());
try {
    await fetch("relative");
} catch (error) {
    console.log((error as Error).message);
}
const response = await fetch(process.argv[2]);
console.log(response.status, await response.text());
