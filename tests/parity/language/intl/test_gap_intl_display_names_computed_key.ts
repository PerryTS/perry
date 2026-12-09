// The program never spells `Intl.DisplayNames` as a property access: the
// compiler must still select the display-name data from the quoted name.
const key = "DisplayNames";
const Computed = (Intl as any)[key];
console.log(new Computed(["en"], { type: "region" }).of("US"));
const Reflected = Reflect.get(Intl, "DisplayNames");
console.log(new Reflected(["de"], { type: "currency" }).of("EUR"));
