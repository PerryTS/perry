// What a match gives: its texts, names and indices, and its array as any other: written, sorted, cut.
const show = (m: any) => console.log(m && [m.length, m.index, m.input.length, JSON.stringify([...m]), JSON.stringify(m.groups), JSON.stringify(m.indices), Object.keys(m).join(), 7 in m, m[7], m[99]].join("|"));
const line = "127.0.0.1 - - [10/Oct/2000:13:55:36 -0700] \"GET /apache_pb.gif HTTP/1.0\" 200 2326";
show(/^(\S+) (\S+) (\S+) \[([^\]]+)\] "(\S+) (\S+) (\S+)" (\d+) (\d+)$/.exec(line));
show(/(?<y>\d{4})-(?<m>\d\d)?(x)?/d.exec("am 2024-05!")); show(/(ü+)(.)?/.exec("aüüü")); show(/(ü+)(😀)/u.exec("aüüü😀z")); show(/b/.exec("a"));
show(/(.*)(q)?/s.exec("z".repeat(70000))); show(/()/.exec("")); show(/(a)|(b)|(c)|(d)|(e)|(f)|(g)|(h)|(i)|(j)|(k)|(l)|(m)|(n)|(o)|(p)|(q)|(r)/.exec("r"));
const m: any = /(\d+)-(\w+)/.exec("x 12-ab y"); m[1] = 12; m[2] = { a: 1 }; m.push("p", 3.5); m[9] = 1; m.extra = 1; console.log(m.length, JSON.stringify(m), m.extra, m.index);
m.sort(); console.log(JSON.stringify(m)); m.length = 1; console.log(JSON.stringify(m), m.groups, Array.isArray(m), m.concat([1]).length, m.map((x: any) => x).index);
const nums: any = /(\d)(\d)(\d)/.exec("123"); for (let i = 0; i < nums.length; i++) nums[i] = +nums[i]; nums[1] += 0.5; console.log(nums.reduce((a: number, b: number) => a + b), nums.join());
console.log([..."a1b22c333".matchAll(/([a-z])(\d+)/g)].map((x) => x[1] + x[2] + x.index).join(), "a-b_c".split(/([-_])/), "x1y2".replace(/(\w)(\d)/g, (...a) => JSON.stringify(a)));
let keep: any[] = []; for (let i = 0; i < 3000; i++) { const r = /(\w+) (\w+)/.exec("word" + i + " other" + i)!; if (i % 300 === 0) keep.push(r); } console.log(keep.map((r) => r[1] + r[2] + r.index).join());
