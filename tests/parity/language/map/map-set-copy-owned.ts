// A copied Map or Set keeps finding array keys that grow, and keeps its young entries alive as their only owner.
const show = (name: string, v: unknown): void => console.log(name + ": " + String(v))
{ // array keys that grow after they were stored, before and after the copy, in small and large collections
  for (const n of [1, 5, 8, 9, 30]) {
    let before = 0, after = 0, both = 0, sets = 0
    for (let g = 0; g < n; g++) {
      const m = new Map<any, number>(), s = new Set<any>()
      let key: number[] = []
      for (let i = 0; i < n; i++) { const k = [i]; if (i === g) key = k; m.set(k, i); s.add(k) }
      const early = new Map(m), earlySet = new Set(s)
      for (let j = 0; j < 100; j++) key.push(j)
      if (early.get(key) === g) after++
      if (earlySet.has(key)) sets++
      const late = new Map(m), lateSet = new Set(s)
      if (late.get(key) === g) before++
      if (lateSet.has(key)) sets++
      for (let j = 0; j < 1000; j++) key.push(j)
      if (late.get(key) === g && early.has(key) && late.delete(key) && late.size === n - 1) both++
    }
    show("grown " + n, before + " " + after + " " + both + " " + sets)
  }
}
{ // a large copy is the only owner of young keys and values while memory is collected
  const fill = (n: number, round: number): Map<any, any> => { const m = new Map<any, any>(); for (let i = 0; i < n; i++) m.set({ id: i, round }, { text: "value " + i + " " + round }); return m }
  const elements = (n: number, round: number): Set<any> => { const s = new Set<any>(); for (let i = 0; i < n; i++) s.add({ text: "element " + i + " " + round }); return s }
  let good = 0
  for (const n of [40, 700, 6000, 40000]) for (let round = 0; round < 4; round++) {
    const m = new Map(fill(n, round)), s = new Set(elements(n, round))
    const waste: any[] = []
    for (let i = 0; i < 150000; i++) { const o = { a: [i, i + 1], b: "x" + i }; if (i % 1000 === 0) waste.push(o) }
    let i = 0
    for (const [k, v] of m) { if (k.id === i && k.round === round && v.text === "value " + i + " " + round) good++; i++ }
    i = 0
    for (const v of s) { if (v.text === "element " + i + " " + round) good++; i++ }
  }
  show("young entries", good)
}
