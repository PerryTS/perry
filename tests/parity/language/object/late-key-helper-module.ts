// Integrity levels and prototype links applied between an object's birth and
// the store of its late key, next to receivers that take the inline store.
import { tell, asProto, reproto, prevent, seal, freeze, opsHits } from "../../../fixtures/programs/fixtures/late_key_integrity/ops.ts";
let hits = 0;
function work(n: number): number {
    let s = 0;
    for (let i = 0; i < n; i++) {
        if (i % 3 === 0) s += i;
        else if (i % 5 === 0) s -= 1;
        else s ^= i;
    }
    return s;
}
// Controls: no operation in between; these take the inline store.
function controlExact(i: number, v: any): any {
    const item: any = { name: "a", event: "press" };
    if (i === -1) hits++;
    item.mouse = v;
    return item;
}
function controlMake(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    if (i < -5) hits++;
    return item;
}
function controlChecked(i: number, v: any): any {
    const item: any = controlMake(i);
    if (i === -1) hits++;
    item.mouse = v;
    return item;
}
tell("control exact", controlExact(1, 1), "none");
tell("control checked", controlChecked(30, 1), "none");

function do_prevent(o: any, i: number): void { if (work(i) === -99999) hits++; prevent(o); }
function made_prevent(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    prevent(item);
    return item;
}
function madeBy_prevent(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    do_prevent(item, i);
    return item;
}
function direct_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    prevent(item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("direct prevent", item, err);
}
function helper_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    do_prevent(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("helper prevent", item, err);
}
function creatorDirect_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = made_prevent(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorDirect prevent", item, err);
}
function creatorHelper_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = madeBy_prevent(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorHelper prevent", item, err);
}
function outlined_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = controlMake(i);
    do_prevent(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("outlined prevent", item, err);
}
function alias_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const other: any = item;
    do_prevent(other, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("alias prevent", item, err);
}
function inArray_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = [item];
    do_prevent(list[0], i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inArray prevent", item, err);
}
function pushed_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = []; list.push(item);
    for (const x of list) prevent(x);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("pushed prevent", item, err);
}
function closure_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    const f = () => prevent(item); f();
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("closure prevent", item, err);
}
function branch_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    if (i > 3) do_prevent(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("branch prevent", item, err);
}
function inCondition_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { if (prevent(item) !== 5) item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inCondition prevent", item, err);
}
function inValue_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { item.mouse = (prevent(item), v); } catch (e) { err = (e as Error).constructor.name; }
    tell("inValue prevent", item, err);
}
function loop_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { for (let k = 0; k < 2; k++) { if (k === 1) do_prevent(item, i); item.mouse = v + k; } } catch (e) { err = (e as Error).constructor.name; }
    tell("loop prevent", item, err);
}
function wrapped_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const box: any = { item };
    prevent(box.item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("wrapped prevent", item, err);
}
function returned_prevent(i: number, v: any): void {
    let err = "none";
    const item: any = controlChecked(i, v);
    do_prevent(item, i);
    try { item.mouse = v + 1; } catch (e) { err = (e as Error).constructor.name; }
    tell("returned prevent", item, err);
}
function do_seal(o: any, i: number): void { if (work(i) === -99999) hits++; seal(o); }
function made_seal(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    seal(item);
    return item;
}
function madeBy_seal(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    do_seal(item, i);
    return item;
}
function direct_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    seal(item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("direct seal", item, err);
}
function helper_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    do_seal(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("helper seal", item, err);
}
function creatorDirect_seal(i: number, v: any): void {
    let err = "none";
    const item: any = made_seal(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorDirect seal", item, err);
}
function creatorHelper_seal(i: number, v: any): void {
    let err = "none";
    const item: any = madeBy_seal(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorHelper seal", item, err);
}
function outlined_seal(i: number, v: any): void {
    let err = "none";
    const item: any = controlMake(i);
    do_seal(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("outlined seal", item, err);
}
function alias_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const other: any = item;
    do_seal(other, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("alias seal", item, err);
}
function inArray_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = [item];
    do_seal(list[0], i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inArray seal", item, err);
}
function pushed_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = []; list.push(item);
    for (const x of list) seal(x);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("pushed seal", item, err);
}
function closure_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    const f = () => seal(item); f();
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("closure seal", item, err);
}
function branch_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    if (i > 3) do_seal(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("branch seal", item, err);
}
function inCondition_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { if (seal(item) !== 5) item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inCondition seal", item, err);
}
function inValue_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { item.mouse = (seal(item), v); } catch (e) { err = (e as Error).constructor.name; }
    tell("inValue seal", item, err);
}
function loop_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { for (let k = 0; k < 2; k++) { if (k === 1) do_seal(item, i); item.mouse = v + k; } } catch (e) { err = (e as Error).constructor.name; }
    tell("loop seal", item, err);
}
function wrapped_seal(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const box: any = { item };
    seal(box.item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("wrapped seal", item, err);
}
function returned_seal(i: number, v: any): void {
    let err = "none";
    const item: any = controlChecked(i, v);
    do_seal(item, i);
    try { item.mouse = v + 1; } catch (e) { err = (e as Error).constructor.name; }
    tell("returned seal", item, err);
}
function do_freeze(o: any, i: number): void { if (work(i) === -99999) hits++; freeze(o); }
function made_freeze(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    freeze(item);
    return item;
}
function madeBy_freeze(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    do_freeze(item, i);
    return item;
}
function direct_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    freeze(item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("direct freeze", item, err);
}
function helper_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    do_freeze(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("helper freeze", item, err);
}
function creatorDirect_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = made_freeze(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorDirect freeze", item, err);
}
function creatorHelper_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = madeBy_freeze(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorHelper freeze", item, err);
}
function outlined_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = controlMake(i);
    do_freeze(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("outlined freeze", item, err);
}
function alias_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const other: any = item;
    do_freeze(other, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("alias freeze", item, err);
}
function inArray_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = [item];
    do_freeze(list[0], i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inArray freeze", item, err);
}
function pushed_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = []; list.push(item);
    for (const x of list) freeze(x);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("pushed freeze", item, err);
}
function closure_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    const f = () => freeze(item); f();
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("closure freeze", item, err);
}
function branch_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    if (i > 3) do_freeze(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("branch freeze", item, err);
}
function inCondition_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { if (freeze(item) !== 5) item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inCondition freeze", item, err);
}
function inValue_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { item.mouse = (freeze(item), v); } catch (e) { err = (e as Error).constructor.name; }
    tell("inValue freeze", item, err);
}
function loop_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { for (let k = 0; k < 2; k++) { if (k === 1) do_freeze(item, i); item.mouse = v + k; } } catch (e) { err = (e as Error).constructor.name; }
    tell("loop freeze", item, err);
}
function wrapped_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const box: any = { item };
    freeze(box.item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("wrapped freeze", item, err);
}
function returned_freeze(i: number, v: any): void {
    let err = "none";
    const item: any = controlChecked(i, v);
    do_freeze(item, i);
    try { item.mouse = v + 1; } catch (e) { err = (e as Error).constructor.name; }
    tell("returned freeze", item, err);
}
function do_proto(o: any, i: number): void { if (work(i) === -99999) hits++; asProto(o); }
function made_proto(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    asProto(item);
    return item;
}
function madeBy_proto(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    do_proto(item, i);
    return item;
}
function direct_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    asProto(item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("direct proto", item, err);
}
function helper_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    do_proto(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("helper proto", item, err);
}
function creatorDirect_proto(i: number, v: any): void {
    let err = "none";
    const item: any = made_proto(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorDirect proto", item, err);
}
function creatorHelper_proto(i: number, v: any): void {
    let err = "none";
    const item: any = madeBy_proto(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorHelper proto", item, err);
}
function outlined_proto(i: number, v: any): void {
    let err = "none";
    const item: any = controlMake(i);
    do_proto(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("outlined proto", item, err);
}
function alias_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const other: any = item;
    do_proto(other, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("alias proto", item, err);
}
function inArray_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = [item];
    do_proto(list[0], i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inArray proto", item, err);
}
function pushed_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = []; list.push(item);
    for (const x of list) asProto(x);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("pushed proto", item, err);
}
function closure_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    const f = () => asProto(item); f();
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("closure proto", item, err);
}
function branch_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    if (i > 3) do_proto(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("branch proto", item, err);
}
function inCondition_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { if (asProto(item) !== 5) item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inCondition proto", item, err);
}
function inValue_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { item.mouse = (asProto(item), v); } catch (e) { err = (e as Error).constructor.name; }
    tell("inValue proto", item, err);
}
function loop_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { for (let k = 0; k < 2; k++) { if (k === 1) do_proto(item, i); item.mouse = v + k; } } catch (e) { err = (e as Error).constructor.name; }
    tell("loop proto", item, err);
}
function wrapped_proto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const box: any = { item };
    asProto(box.item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("wrapped proto", item, err);
}
function returned_proto(i: number, v: any): void {
    let err = "none";
    const item: any = controlChecked(i, v);
    do_proto(item, i);
    try { item.mouse = v + 1; } catch (e) { err = (e as Error).constructor.name; }
    tell("returned proto", item, err);
}
function do_reproto(o: any, i: number): void { if (work(i) === -99999) hits++; reproto(o); }
function made_reproto(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    reproto(item);
    return item;
}
function madeBy_reproto(i: number): any {
    const item: any = { name: "n" + work(i), event: "press" };
    do_reproto(item, i);
    return item;
}
function direct_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    reproto(item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("direct reproto", item, err);
}
function helper_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    do_reproto(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("helper reproto", item, err);
}
function creatorDirect_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = made_reproto(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorDirect reproto", item, err);
}
function creatorHelper_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = madeBy_reproto(i);
    
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("creatorHelper reproto", item, err);
}
function outlined_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = controlMake(i);
    do_reproto(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("outlined reproto", item, err);
}
function alias_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const other: any = item;
    do_reproto(other, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("alias reproto", item, err);
}
function inArray_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = [item];
    do_reproto(list[0], i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inArray reproto", item, err);
}
function pushed_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const list: any[] = []; list.push(item);
    for (const x of list) reproto(x);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("pushed reproto", item, err);
}
function closure_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    const f = () => reproto(item); f();
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("closure reproto", item, err);
}
function branch_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    if (i > 3) do_reproto(item, i);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("branch reproto", item, err);
}
function inCondition_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { if (reproto(item) !== 5) item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("inCondition reproto", item, err);
}
function inValue_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { item.mouse = (reproto(item), v); } catch (e) { err = (e as Error).constructor.name; }
    tell("inValue reproto", item, err);
}
function loop_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" };
    
    try { for (let k = 0; k < 2; k++) { if (k === 1) do_reproto(item, i); item.mouse = v + k; } } catch (e) { err = (e as Error).constructor.name; }
    tell("loop reproto", item, err);
}
function wrapped_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = { name: "a", event: "press" }; const box: any = { item };
    reproto(box.item);
    try { item.mouse = v; } catch (e) { err = (e as Error).constructor.name; }
    tell("wrapped reproto", item, err);
}
function returned_reproto(i: number, v: any): void {
    let err = "none";
    const item: any = controlChecked(i, v);
    do_reproto(item, i);
    try { item.mouse = v + 1; } catch (e) { err = (e as Error).constructor.name; }
    tell("returned reproto", item, err);
}
direct_prevent(30, 1);
helper_prevent(30, 1);
creatorDirect_prevent(30, 1);
creatorHelper_prevent(30, 1);
outlined_prevent(30, 1);
alias_prevent(30, 1);
inArray_prevent(30, 1);
pushed_prevent(30, 1);
closure_prevent(30, 1);
branch_prevent(30, 1);
inCondition_prevent(30, 1);
inValue_prevent(30, 1);
loop_prevent(30, 1);
wrapped_prevent(30, 1);
returned_prevent(30, 1);
direct_seal(30, 1);
helper_seal(30, 1);
creatorDirect_seal(30, 1);
creatorHelper_seal(30, 1);
outlined_seal(30, 1);
alias_seal(30, 1);
inArray_seal(30, 1);
pushed_seal(30, 1);
closure_seal(30, 1);
branch_seal(30, 1);
inCondition_seal(30, 1);
inValue_seal(30, 1);
loop_seal(30, 1);
wrapped_seal(30, 1);
returned_seal(30, 1);
direct_freeze(30, 1);
helper_freeze(30, 1);
creatorDirect_freeze(30, 1);
creatorHelper_freeze(30, 1);
outlined_freeze(30, 1);
alias_freeze(30, 1);
inArray_freeze(30, 1);
pushed_freeze(30, 1);
closure_freeze(30, 1);
branch_freeze(30, 1);
inCondition_freeze(30, 1);
inValue_freeze(30, 1);
loop_freeze(30, 1);
wrapped_freeze(30, 1);
returned_freeze(30, 1);
direct_proto(30, 1);
helper_proto(30, 1);
creatorDirect_proto(30, 1);
creatorHelper_proto(30, 1);
outlined_proto(30, 1);
alias_proto(30, 1);
inArray_proto(30, 1);
pushed_proto(30, 1);
closure_proto(30, 1);
branch_proto(30, 1);
inCondition_proto(30, 1);
inValue_proto(30, 1);
loop_proto(30, 1);
wrapped_proto(30, 1);
returned_proto(30, 1);
direct_reproto(30, 1);
helper_reproto(30, 1);
creatorDirect_reproto(30, 1);
creatorHelper_reproto(30, 1);
outlined_reproto(30, 1);
alias_reproto(30, 1);
inArray_reproto(30, 1);
pushed_reproto(30, 1);
closure_reproto(30, 1);
branch_reproto(30, 1);
inCondition_reproto(30, 1);
inValue_reproto(30, 1);
loop_reproto(30, 1);
wrapped_reproto(30, 1);
returned_reproto(30, 1);
console.log(hits, opsHits());
