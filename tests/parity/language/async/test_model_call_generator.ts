async function* sse() { yield {data: 1}; }
async function run() {
    for await (const {data} of sse()) console.log(data);
    for await (const {data} of sse()) { console.log(data); break; }
}
run();
