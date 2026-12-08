//! The analyzer on the three languages of the core pack.

use forjen_contract::analysis::{Analysis, Entity, EntityKind};
use forjen_static::analyze::{Limits, MODULE, analyze, analyze_many};
use forjen_static::cache::Cache;
use forjen_static::lang::Languages;

fn run(path: &str, text: &str) -> Analysis {
    let langs = Languages::core();
    let analysis = analyze(langs.for_path(path).unwrap(), path, text, &Limits::default());
    assert_eq!(analysis.error, None);
    analysis
}

fn entity<'a>(analysis: &'a Analysis, name: &str) -> &'a Entity {
    analysis
        .entities
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("no entity {name}; have {:?}", analysis.entities.iter().map(|e| &e.name).collect::<Vec<_>>()))
}

const PYTHON: &str = r#""""Module documentation is not code."""
import os
from pkg.sub import thing, other as alias


class Service:
    """Docs."""

    def save(self, item, *, force=False):
        """Docs are not code."""
        # a comment is not code
        if item is None:
            return None
        elif force and item.ready or item.late:
            for part in item.parts:
                if part.bad:
                    raise ValueError(part)
        else:
            pass
        return [p for p in item.parts if p.ok]

    def name(self):
        return "service"  # noqa


def helper(a, b, c):
    try:
        return a if b else c
    except KeyError:
        return None
"#;

/// The fine points of the metrics. The numbers are the ones the reference implementation of these
/// definitions gives for the same text (an AST-based analyzer; see PROVENANCE.md).
const PYTHON_FINE_POINTS: &str = r#"import functools

TABLE = {
    "a": [n for n in range(3) if n],
    "b": 2,
}

if TABLE:
    for key in TABLE:
        print(key)


class Repo:
    @functools.lru_cache(
        maxsize=8,
    )
    def load(self, key):
        try:
            with open(key) as handle:
                if handle:
                    return handle.read()
        except OSError:
            return None
        else:
            return ""
        finally:
            pass


def outer(self, items):
    def inner(item):
        if item:
            for part in item:
                if part:
                    return part
        return None

    text = """one

    three"""
    for item in items if items else []:
        while item and inner(item):
            item = None
    return [x for x in items if x if x > 1], text
"#;

#[test]
fn python_fine_points_match_the_reference() {
    let a = run("src/fine.py", PYTHON_FINE_POINTS);
    assert_eq!(a.code_lines, 37, "every line of a multi-line string is code");
    let numbers = |name: &str| {
        let e = entity(&a, name);
        (e.code_lines, e.cyclomatic, e.cognitive, e.nesting, e.params)
    };
    // Decorators are part of the definition's size. `try` and `with` are blocks (nesting 3) that do
    // not break the flow: the `if` inside them costs 1, the handler 1, and the `else` of a `try` nothing.
    assert_eq!(entity(&a, "Repo").code_lines, 15);
    assert_eq!(numbers("Repo.load"), (14, 3, 2, 3, 1));
    // What a nested function does adds to the outer one, a level deeper (6 + 3), and it is measured on
    // its own too. The loop header's conditional is read before entering the loop. Each `if` of a
    // comprehension costs 1. `self` is the receiver only in a method.
    assert_eq!(numbers("outer"), (14, 8, 16, 2, 2));
    assert_eq!(numbers("outer.inner"), (6, 4, 6, 3, 1));
    // Module level: the control flow is a function body; the table of constants above it is not.
    assert_eq!(numbers(MODULE), (3, 3, 3, 2, 0));
}

/// The same for TypeScript: the numbers of the reference implementation (built on the TypeScript
/// compiler) for this text.
const TYPESCRIPT_FINE_POINTS: &str = r#"import { computed, inject } from './kit';

@Component({
  selector: 'app-cart',

  template: `
    <p>cart</p>

    <p>total</p>
  `,
})
export class Cart {
  private readonly api = inject(Api);
  readonly total = computed(() => (this.items().length ? this.sum() : 0));
  readonly options = { load: () => this.api.load(), retry: 2 };

  @HostListener('window:keydown', ['$event'])
  onKey(event: KeyboardEvent): void {
    try {
      if (event.key === 'Enter' && (this.ready() || this.forced)) this.submit();
    } catch (error) {
      this.cache ??= error;
    }
  }

  go = (): void => {
    const rows = this.items().filter((item) => item.ok && !item.done);
    for (const row of rows) {
      if (row.a) this.a(row);
      else if (row.b) this.b(row);
      else this.c(row);
    }
  };
}

export abstract class Port {
  abstract print(id: string): Promise<void>;
  abstract open(): void;
}

export const store = signalStore(
  withMethods((state) => ({
    add(item: Item): void {
      if (item) state.push(item);
    },
    clear: () => state.set([]),
  })),
);

describe('cart', () => {
  const build = (n: number) => ({
    count: n,
    label: n > 1 ? 'many' : 'one',
  });
  it('works', () => {
    if (build(1)) expect(true).toBe(true);
  });
});
"#;

#[test]
fn typescript_fine_points_match_the_reference() {
    let a = run("src/fine.ts", TYPESCRIPT_FINE_POINTS);
    assert_eq!(a.code_lines, 50, "the blank lines of a template string are not code");
    let numbers = |name: &str| {
        let e = entity(&a, name);
        (e.line, e.code_lines, e.cyclomatic, e.cognitive, e.nesting, e.params)
    };
    // A class starts at its decorators. Its methods are its members: `onKey` and `go`, not the
    // callbacks its fields hold (`total`) nor the functions inside their values (`load`).
    let cart = entity(&a, "Cart");
    assert_eq!((cart.line, cart.code_lines, cart.methods), (3, 28, 2));
    assert_eq!(numbers("Cart.total"), (14, 1, 2, 1, 0, 0));
    assert_eq!(numbers("Cart.load"), (15, 1, 1, 0, 0, 0));
    // `try` is a block, not a branch; the condition in parentheses is one condition; `??=` decides.
    assert_eq!(numbers("Cart.onKey"), (17, 8, 6, 4, 2, 1));
    // A callback whose result a variable holds is that variable's, here and at any depth.
    assert_eq!(numbers("Cart.go"), (26, 8, 4, 5, 2, 0));
    assert_eq!(numbers("Cart.go.rows"), (27, 1, 2, 1, 0, 1));
    // Members declared without a body are methods of the class and nothing to measure.
    let port = entity(&a, "Port");
    assert_eq!((port.line, port.code_lines, port.methods), (36, 4, 2));
    // A factory's own size leaves out the members of the object it returns.
    assert_eq!(numbers("store"), (42, 2, 1, 0, 0, 1));
    assert_eq!(numbers("store.add"), (43, 3, 2, 1, 1, 1));
    assert_eq!(numbers("store.clear"), (46, 1, 1, 0, 0, 0));
    // Test blocks only group: `describe` and `it` are not entities, what they define is.
    assert_eq!(numbers("build"), (51, 2, 2, 1, 0, 1));
    assert_eq!(a.entities.len(), 11);
}

const TYPESCRIPT_WHO_OWNS_WHAT: &str = r#"class Box {
  toggle(rows: Row[]): void {
    if (this.all()) this.clear();
    else for (const r of rows) if (!r.done) this.pick(r);
  }

  open(req: Req): void {
    req.onsuccess = () => {
      if (req.result) this.ready();
    };
  }
}

const spy = mock(function (this: Box) {
  return this;
});

@Sealed()
/** Stays with the class it documents. */
class Late {}

describe.each(CASES)('box %s', () => {
  const build = (size: number) => new Box(size);
});
"#;

#[test]
fn typescript_callbacks_chains_and_decorators_match_the_reference() {
    let a = run("src/box.ts", TYPESCRIPT_WHO_OWNS_WHAT);
    let numbers = |name: &str| {
        let e = entity(&a, name);
        (e.line, e.code_lines, e.cyclomatic, e.cognitive, e.nesting, e.params)
    };
    // `else for` is not an `else if`: the loop is a level deeper, like the block it stands for.
    assert_eq!(numbers("Box.toggle"), (2, 4, 4, 7, 3, 1));
    // A callback assigned to a property inside a function is part of that function, not an entity.
    assert_eq!(numbers("Box.open"), (7, 5, 2, 2, 1, 1));
    // `this: Box` types the receiver: it is not an argument.
    assert_eq!(numbers("spy"), (14, 3, 1, 0, 0, 0));
    // A comment between a decorator and its class does not separate them.
    let late = entity(&a, "Late");
    assert_eq!((late.line, late.code_lines), (18, 2));
    // `describe.each(cases)(…)` is a test block like `describe(…)`: only what it defines is measured.
    assert_eq!(numbers("build"), (23, 1, 1, 0, 0, 1));
    assert_eq!(a.entities.len(), 6);
}

#[test]
fn a_non_null_assertion_before_a_comparison_does_not_open_a_condition_of_its_own() {
    // The grammar reads `a && b()! >= 0` as `(a && b())! >= 0`: the operator is still part of the
    // condition around the comparison, as the reference counts it.
    let source = "class Form {\n  plain = computed(() => this.a() && (this.b() || (this.c() && this.d() >= 0)));\n  asserted = computed(() => this.a() && (this.b() || (this.c() && this.d()! >= 0)));\n  alone = computed(() => this.a() && this.d()! >= 0);\n  mixed = computed(() => (this.p() ?? 0) > 0 && (this.c() || this.d()! >= 0));\n}\n";
    let a = run("src/form.ts", source);
    let numbers = |name: &str| (entity(&a, name).cyclomatic, entity(&a, name).cognitive);
    assert_eq!(numbers("Form.plain"), (4, 1));
    assert_eq!(numbers("Form.asserted"), numbers("Form.plain"));
    assert_eq!(numbers("Form.alone"), (2, 1));
    assert_eq!(numbers("Form.mixed"), (4, 2), "the `??` under a comparison is a condition of its own; the alternatives in parentheses are not");
}

#[test]
fn a_comment_between_strings_written_one_after_another_is_not_code() {
    let source = "def script(path):\n    return (\n        \"import sys\\n\"\n        # Why the next line is there.\n        f\"sys.path.insert(0, {path!r})\\n\"  # noqa: E501\n\n        \"raise SystemExit(0)\\n\"\n    )\n\n\ndef text():\n    return \"\"\"one\n\n# not a comment: part of the value\nthree\"\"\"\n";
    let a = run("src/script.py", source);
    assert_eq!(entity(&a, "script").code_lines, 6, "eight lines, less the comment and the empty one");
    assert_eq!(entity(&a, "text").code_lines, 5, "every line of one string is code");
    assert_eq!(a.suppressions.len(), 1, "a comment between the strings is read as a comment: {:?}", a.suppressions);
}

#[test]
fn python_entities_and_metrics() {
    let a = run("src/service.py", PYTHON);
    let class = entity(&a, "Service");
    assert_eq!(class.kind, EntityKind::Class);
    assert_eq!(class.methods, 2);
    assert_eq!(class.member_hashes.len(), 2);
    let save = entity(&a, "Service.save");
    assert_eq!(save.params, 2, "self does not count; the bare * is not a parameter");
    // 1 + if + elif + and + or + for + if + comprehension for + comprehension if
    assert_eq!(save.cyclomatic, 9);
    assert_eq!(save.nesting, 3, "if > for > if");
    // if(1) + elif(1) + two operator runs(2) + for(2) + nested if(3) + else(1) + comprehension if(1)
    assert_eq!(save.cognitive, 11);
    assert_eq!(save.code_lines, 10, "the docstring and the comment are not code");
    let helper = entity(&a, "helper");
    assert_eq!((helper.params, helper.cyclomatic, helper.nesting), (3, 3, 1));
    assert_eq!(a.suppressions.len(), 1);
    assert!(!a.suppressions[0].justified);
    let modules: Vec<_> = a.imports.iter().map(|i| i.module.as_str()).collect();
    assert_eq!(modules, ["os", "pkg.sub"]);
    assert_eq!(a.imports[1].names, ["thing", "other"]);
    assert!(a.entities.iter().all(|e| e.name != MODULE), "no control flow at module level");
}

#[test]
fn moved_and_renamed_code_keeps_its_hash() {
    let a = run("a.py", "def first(x):\n    if x:\n        return x + 1\n    return 0\n");
    let b = run(
        "b.py",
        "class Box:\n    def second(x):\n        # moved, renamed, re-indented\n        if x:\n            return x + 1\n\n        return 0\n",
    );
    assert_eq!(entity(&a, "first").hash, entity(&b, "Box.second").hash);
    let c = run("c.py", "def first(x):\n    if x:\n        return x + 2\n    return 0\n");
    assert_ne!(entity(&a, "first").hash, entity(&c, "first").hash);
}

#[test]
fn a_script_body_is_an_entity() {
    let a = run("tool.py", "import sys\n\nfor arg in sys.argv:\n    if arg == '-v':\n        print(arg)\n\n\ndef main():\n    pass\n");
    let module = entity(&a, MODULE);
    assert_eq!((module.cyclomatic, module.nesting, module.code_lines), (3, 2, 3));
}

const TYPESCRIPT: &str = r#"import { a } from './a';
import type { B } from "../b";
export { c } from './c';

// eslint-disable-next-line no-console -- the CLI prints its result
console.log(a);
// @ts-ignore
export const pick = (items: string[], wanted?: string) => {
  if (!wanted) {
    return items;
  } else if (wanted === '*' || wanted === 'all') {
    return items.filter((item) => item ? true : false);
  } else {
    return [];
  }
};

export class Cart {
  total = (rows: number[]) => rows.length;

  add(row: number, qty: number, note: string): void {
    switch (qty) {
      case 0:
        break;
      default:
        for (const n of [row]) {
          while (n > 0 && qty > 0) {
            qty--;
          }
        }
    }
  }
}

function plain() {}
"#;

#[test]
fn typescript_entities_and_metrics() {
    let a = run("src/cart.ts", TYPESCRIPT);
    let pick = entity(&a, "pick");
    assert_eq!(pick.params, 2);
    // 1 + if + else-if + || + ternary
    assert_eq!(pick.cyclomatic, 5);
    assert_eq!(pick.nesting, 1, "an else-if continues the chain, it does not nest");
    // if(1) + else-if(1) + ||(1) + ternary inside a callback inside the chain(1+2) + else(1)
    assert_eq!(pick.cognitive, 7);
    let add = entity(&a, "Cart.add");
    assert_eq!(add.params, 3);
    assert_eq!(add.nesting, 3, "switch > for > while");
    // 1 + case + for + while + &&
    assert_eq!(add.cyclomatic, 5);
    assert_eq!(entity(&a, "Cart").methods, 2, "a field holding an arrow function is a method");
    entity(&a, "Cart.total");
    entity(&a, "plain");
    let modules: Vec<_> = a.imports.iter().map(|i| i.module.as_str()).collect();
    assert_eq!(modules, ["./a", "../b", "./c"]);
    let justified: Vec<bool> = a.suppressions.iter().map(|s| s.justified).collect();
    assert_eq!(justified, [true, false]);
}

#[test]
fn jsx_and_plain_javascript_parse() {
    let a = run("ui/App.jsx", "export function App({ items }) {\n  return <ul>{items.map((i) => <li key={i}>{i}</li>)}</ul>;\n}\n");
    assert_eq!(entity(&a, "App").cyclomatic, 1);
    let b = run("scripts/run.mjs", "const go = async (x) => { if (x) { await x(); } };\n");
    assert_eq!(entity(&b, "go").cyclomatic, 2);
}

const RUST: &str = r#"use crate::model::Item;
use std::fmt;

/// Documentation comments are comments.
pub struct Store {
    items: Vec<Item>,
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub fn find(&self, id: u32, strict: bool) -> Option<&Item> {
        let found = self.items.iter().find(|item| item.id == id && item.live);
        match found {
            Some(item) if strict => {
                if item.live { Some(item) } else { None }
            }
            Some(item) => Some(item),
            None => None,
        }
    }
}

impl fmt::Display for Store {
    #[expect(unused, reason = "kept for the trait")]
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.items.len())
    }
}

fn free(a: i32) -> i32 {
    loop {
        if a > 0 { break a; } else if a < -5 { break 0; }
    }
}
"#;

#[test]
fn rust_entities_and_metrics() {
    let a = run("src/store.rs", RUST);
    let find = entity(&a, "Store.find");
    assert_eq!(find.params, 2, "&self does not count");
    // 1 + && (closure belongs to the function) + 3 arms + if
    assert_eq!(find.cyclomatic, 6);
    assert_eq!(find.nesting, 2, "match > if");
    entity(&a, "Store.fmt");
    assert_eq!(a.entities.iter().filter(|e| e.name == "Store" && e.kind == EntityKind::Class).count(), 2);
    let free = entity(&a, "free");
    assert_eq!((free.cyclomatic, free.nesting), (4, 2));
    let modules: Vec<_> = a.imports.iter().map(|i| i.module.as_str()).collect();
    assert_eq!(modules, ["crate::model::Item"], "only imports inside the crate are edges");
    let justified: Vec<bool> = a.suppressions.iter().map(|s| s.justified).collect();
    assert_eq!(justified, [false, true]);
}

fn repeated(body_var: &str, literal: &str) -> String {
    format!(
        "def f_{body_var}(rows):\n    total = 0\n    for {body_var} in rows:\n        if {body_var}.price > {literal}:\n            total += {body_var}.price * {body_var}.qty\n        else:\n            total -= {body_var}.discount\n    result = compute(total, rows)\n    log.info(result)\n    return result\n"
    )
}

#[test]
fn clones_match_through_renamed_locals_and_changed_literals() {
    let a = run("a.py", &repeated("row", "10"));
    let b = run("b.py", &repeated("line", "99"));
    assert!(!a.windows.is_empty());
    let hashes = |x: &Analysis| x.windows.iter().map(|w| w.hash.clone()).collect::<Vec<_>>();
    assert_eq!(hashes(&a), hashes(&b));
    let c = run("c.py", &repeated("row", "10").replace("compute(", "other("));
    assert_ne!(hashes(&a), hashes(&c), "a different called function is different code");
}

#[test]
fn generated_files_are_recognized_by_their_header() {
    assert!(run("api.py", "# Code generated by protoc. DO NOT EDIT.\nx = 1\n").generated);
    assert!(!run("api.py", "x = 'DO NOT EDIT'\n").generated);
}

#[test]
fn hostile_input_is_bounded() {
    let langs = Languages::core();
    let lang = langs.for_path("a.py").unwrap();
    let big = "x = 1\n".repeat(600_000);
    assert!(analyze(lang, "a.py", &big, &Limits::default()).error.unwrap().contains("larger"));
    let deep = format!("x = {}1{}\n", "(".repeat(5000), ")".repeat(5000));
    let out = analyze_many(&langs, &[("deep.py".into(), deep)], &Limits::default(), &Cache::off());
    assert!(out["deep.py"].error.as_ref().unwrap().contains("deeper"));
    let broken = run("b.py", "def f(:\n   retur 3 +\nclass (\n");
    assert!(broken.code_lines > 0, "a file that does not parse cleanly is still measured");
    let binary = analyze(lang, "c.py", "\u{0}\u{1}\u{2}\u{fffd}\u{fffd}", &Limits::default());
    assert_eq!(binary.error, None);
}

#[test]
fn a_function_knows_where_its_body_begins() {
    let python = run("a.py", "@decorator\ndef f(\n    a: int,\n) -> int:\n    \"\"\"Docs.\"\"\"\n    return a\n");
    assert_eq!(entity(&python, "f").body_line, 5, "the first line of the body, a docstring included");
    let typescript = run("a.ts", "export function f(\n  a: number,\n): number {\n  return a;\n}\nexport const g = (a: number) => a;\n");
    assert_eq!(entity(&typescript, "f").body_line, 3, "the line the body block opens on");
    assert_eq!(entity(&typescript, "g").body_line, 6, "an expression body");
    let class = run("b.py", "class C:\n    x = 1\n");
    assert!(class.entities.iter().all(|e| e.body_line == 0), "only functions have one");
}
