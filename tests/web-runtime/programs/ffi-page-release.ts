declare function host_listen(fn: (event: any) => void): void;
declare function host_is_first(event: any): boolean;

let first: any;
let seen = 0;
host_listen(event => {
    first ??= event;
    seen++;
    if (event === first && seen > 1) console.log("the first again after", seen - 1, host_is_first(event));
});
