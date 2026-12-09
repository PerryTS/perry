//! Rule DEFKEY-PROTO: `Object.defineProperty(o, k, d)` where `k` holds
//! finitely many String constants (a decorator helper's key parameter, one
//! member name per call) and `o` is a class prototype
//! defines those keys by name (ECMA-262 20.1.2.4, 7.1.19), as a literal key
//! does. Before, the define took the any-key path on the prototype: every
//! decorated member under every key, so `this.reuse(c)` also called the
//! decorated `refresh` with `c` (Feather PerryCode round 43: TerminalInstance
//! `relaunch`'s `{ ...this._shellLaunchConfig }` reached
//! `_refreshShellIntegrationInfoStatus(instance)`).
use super::*;

const DECO: &str = "var __defProp = Object.defineProperty;\n\
var __getOwnPropDesc = Object.getOwnPropertyDescriptor;\n\
var __decorateClass = (decorators: any, target: any, key: any, kind: any) => {\n\
  var result = kind > 1 ? void 0 : kind ? __getOwnPropDesc(target, key) : target;\n\
  for (var i = decorators.length - 1, decorator; i >= 0; i--)\n\
    if (decorator = decorators[i])\n\
      result = (kind ? decorator(target, key, result) : decorator(result)) || result;\n\
  if (kind && result) __defProp(target, key, result);\n\
  return result;\n\
};\n\
function debounce(delay: number) {\n\
  return (_t: any, key: any, descriptor: any) => {\n\
    const fn = descriptor.value;\n\
    const timerKey = `$debounce$${key}`;\n\
    descriptor.value = function (this: any, ...args: any[]) {\n\
      clearTimeout(this[timerKey]);\n\
      this[timerKey] = setTimeout(() => { fn.apply(this, args); }, delay);\n\
    };\n\
  };\n\
}\n";

fn sites<'a>(pf: &'a ProgramFacts, src: &str, marker: &str, key: &str) -> Vec<&'a SiteFacts> {
    let m = src
        .find(marker)
        .unwrap_or_else(|| panic!("marker {marker}"));
    let start = src[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == key && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(!s.is_empty(), "no `{key}` site on the {marker} line");
    s
}

fn receivers(pf: &ProgramFacts, src: &str, marker: &str, key: &str) -> Vec<String> {
    let mut r: Vec<String> = (sites(pf, src, marker, key).iter())
        .flat_map(|s| s.receivers.iter().cloned())
        .collect();
    r.sort();
    r.dedup();
    r
}

#[test]
fn a_decorated_member_defined_through_a_key_parameter_stays_under_its_name() {
    let src = format!(
        "{DECO}\
         class Caps {{ n = 1; }}\n\
         class Term {{\n\
           capabilities = new Caps();\n\
           cfg: any = {{ a: 1 }};\n\
           relaunch() {{ const c = {{ ...this.cfg }}; this.reuse(c, true); }}\n\
           reuse(shell: any, reset: boolean) {{ this.cfg = shell; }}\n\
           refresh(instance: any) {{ return instance.capabilities.n; // SITE\n }}\n\
         }}\n\
         __decorateClass([debounce(50)], Term.prototype, \"refresh\", 1);\n\
         __decorateClass([debounce(10)], Term.prototype, \"relaunch\", 1);\n\
         const t = new Term();\n\
         t.relaunch();\n\
         t.refresh(t);\n"
    );
    let pf = facts(&src);
    let r = receivers(&pf, &src, "// SITE", "capabilities");
    assert!(r.iter().all(|x| x.ends_with(":Term")), "{r:?}");
}
