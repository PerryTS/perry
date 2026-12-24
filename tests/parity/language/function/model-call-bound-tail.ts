function show(x: any, y: any, z: any) {
    console.log(arguments.length, x && x.tag, y, z);
}
function relay(fn: any, ...xs: any[]) { setImmediate(fn, ...xs); }
const prefix = {tag: 1};
setImmediate(show.bind(null, prefix), 2);
relay(show, prefix, 3, 4);
relay(show.bind(null, prefix), 5, 6);
const arr: any[] = [prefix, 7];
show.bind(null, ...arr)(8);
