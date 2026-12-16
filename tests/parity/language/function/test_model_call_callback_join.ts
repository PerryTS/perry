function directFirst(x: any = {tag: 1}, ...rest: any[]) {
    console.log(x.tag, arguments.length, rest.length, 0 in arguments);
}
function timerFirst(x: any = {tag: 2}, ...rest: any[]) {
    console.log(x.tag, arguments.length, rest.length, 0 in arguments);
}
directFirst({tag: 3}, 4);
setImmediate(directFirst);
setImmediate(timerFirst);
timerFirst({tag: 5}, 6);
