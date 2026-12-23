// #17646: a throw caught by the program ends the options of the inspection it left.
import util from "node:util";
const boom={[util.inspect.custom](){throw new Error("x")}};
const show=(n:string)=>{console.log(n,{a:{b:{c:{d:1}}},s:Symbol("q"),get q(){return 1},[util.inspect.custom]:undefined});console.log([1,2,3,4,5]);console.log({b:2,a:1},{[util.inspect.custom](){return "CUSTOM"}})};
const tr=(n:string,f:()=>void)=>{try{f();console.log(n,"no throw")}catch(e:any){console.log(n,e.message)}show(n)};
tr("table",()=>console.table([{a:boom}]));
tr("pct-s",()=>console.log(util.format("%s",{k:boom,toString:undefined})));
tr("pct-o",()=>console.log(util.format("%o",{k:boom})));
tr("inspect",()=>console.log(util.inspect({k:boom},{depth:0,showHidden:true,sorted:true,getters:true,compact:false} as any)));
tr("dir",()=>console.dir({k:boom},{depth:0,showHidden:true}));
tr("fwo",()=>console.log(util.formatWithOptions({depth:0,showHidden:true,compact:false},"%O",{k:boom})));
tr("group",()=>console.group({k:boom}));
tr("deep",()=>util.isDeepStrictEqual({get a(){throw new Error("eq")}},{a:1}));
// an outer inspection keeps its limits when its hook catches a nested throw
console.log(util.inspect({h:{[util.inspect.custom](){try{util.inspect({k:boom},{depth:5})}catch{}return "ok"}},z:{y:{x:1}}},{depth:1}));
// What a hook prints itself does not follow the inspection that runs it.
const chatty={[util.inspect.custom](){console.log({a:{b:1}},Array(5).fill(0));return "chatty"}};
console.table([{a:chatty}]);
console.log(util.inspect({chatty},{depth:0,showHidden:true}));
console.log(util.format("%o",[chatty]));
const getter={get g(){console.log({a:{b:1}},Array(5).fill(0));return {x:{y:1}}}};
console.log(util.inspect(getter,{getters:true,depth:0}));
