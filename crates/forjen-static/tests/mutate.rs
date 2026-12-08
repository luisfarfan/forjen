//! Mutant generation and planning, on small sources of each language.

use std::collections::BTreeSet;

use forjen_static::diff::Tree;
use forjen_static::lang::Languages;
use forjen_static::mutate::{Declared, Mutant, Source, plan as make_plan};

const STOCK: &str = "AUDIT = []\n\n\ndef allow() -> bool:\n    return False\n\n\ndef take(stock: int, qty: int) -> int:\n    if qty <= 0:\n        raise ValueError(\"qty\")\n    if qty > stock and not allow():\n        raise ValueError(\"short\")\n    AUDIT.append(qty)\n    return stock - qty\n";

fn mutants(path: &str, text: &str, function: &str) -> Vec<(u32, String, String)> {
    let langs = Languages::core();
    let source = Source::parse(langs.for_path(path).unwrap(), path, text).unwrap();
    let generated = source.mutants(function).unwrap();
    generated.mutants.into_iter().map(|m| (m.line, m.operator, m.description)).collect()
}

fn row(line: u32, operator: &str, description: &str) -> (u32, String, String) {
    (line, operator.to_string(), description.to_string())
}

#[test]
fn python_yields_the_reference_mutants_in_order() {
    let want = vec![
        row(9, "condition", "condition → not condition"),
        row(9, "compare", "<= → <"),
        row(9, "constant", "0 → 1"),
        row(11, "condition", "condition → not condition"),
        row(11, "boolean", "and → or"),
        row(11, "compare", "> → >="),
        row(11, "boolean", "not x → x"),
        row(13, "statement", "remove the call AUDIT.append"),
        row(14, "arithmetic", "- → +"),
    ];
    assert_eq!(mutants("stock.py", STOCK, "take"), want);
}

#[test]
fn a_mutant_is_a_byte_range_and_applies_to_the_text() {
    let langs = Languages::core();
    let source = Source::parse(langs.for_path("stock.py").unwrap(), "stock.py", STOCK).unwrap();
    let all: Vec<Mutant> = source.mutants("take").unwrap().mutants;
    let last = all.last().unwrap();
    assert_eq!(&STOCK[last.start_byte..last.end_byte], "-");
    assert_eq!(last.replacement, "+");
    assert!(last.apply(STOCK).ends_with("    return stock + qty\n"));
    let first = &all[0];
    assert!(first.apply(STOCK).contains("    if not (qty <= 0):\n"));
    let append = all.iter().find(|m| m.operator == "statement").unwrap();
    assert!(append.apply(STOCK).contains("    pass\n    return stock - qty"));
}

#[test]
fn python_covers_each_operator_family_and_leaves_alone_what_is_not_logic() {
    let text = "@deco(1 + 1)\ndef f(a: int = 1 + 1, b=2) -> int:\n    s = \"x < y\" + f\"{1 + 2}\"\n    t = a if b is not None else 0\n    while a not in b:\n        a = a * 2\n    elif_ = 1.5\n    if x:\n        pass\n    elif y:\n        pass\n    return True\n";
    let got = mutants("m.py", text, "f");
    let described: Vec<&str> = got.iter().map(|(_, _, d)| d.as_str()).collect();
    assert_eq!(
        described,
        [
            "+ → -",
            "condition → not condition",
            "is not → is",
            "0 → 1",
            "condition → not condition",
            "not in → in",
            "* → /",
            "2 → 3",
            "1.5 → 2.5",
            "condition → not condition",
            "condition → not condition",
            "True → False"
        ]
    );
}

#[test]
fn nested_functions_of_the_body_are_mutated_with_it() {
    let text = "def outer(a):\n    def inner(b):\n        return b > 1\n    return inner(a)\n";
    assert_eq!(mutants("m.py", text, "outer").len(), 2);
    assert_eq!(mutants("m.py", text, "outer.inner").len(), 2);
}

#[test]
fn a_function_with_nothing_to_mutate_yields_nothing() {
    assert!(mutants("m.py", "def f(x):\n    return x\n", "f").is_empty());
    let langs = Languages::core();
    let source = Source::parse(langs.for_path("m.py").unwrap(), "m.py", "def f(x):\n    return x\n").unwrap();
    assert!(source.mutants("g").unwrap_err().contains("not a function"));
}

#[test]
fn typescript_has_the_natural_equivalents() {
    let text = "class Money {\n  add(a: number, b = 2): number {\n    if (a > 0 && !b || a === 1) { return a + 1; }\n    while (a < 3) { a = a - 1; }\n    const z = a ? 1 : \"s\";\n    audit.push(a);\n    await this.sync();\n    return !flag && true;\n  }\n}\n";
    let got: Vec<String> = mutants("m.ts", text, "Money.add").into_iter().map(|(line, op, d)| format!("{line} {op} {d}")).collect();
    assert_eq!(
        got,
        [
            "3 condition condition → !condition",
            "3 boolean || → &&",
            "3 boolean && → ||",
            "3 compare > → >=",
            "3 constant 0 → 1",
            "3 boolean !x → x",
            "3 compare === → !==",
            "3 constant 1 → 2",
            "3 arithmetic + → -",
            "3 constant 1 → 2",
            "4 condition condition → !condition",
            "4 compare < → <=",
            "4 constant 3 → 4",
            "4 arithmetic - → +",
            "4 constant 1 → 2",
            "5 condition condition → !condition",
            "5 constant 1 → 2",
            "6 statement remove the call audit.push",
            "7 statement remove the call call",
            "8 boolean && → ||",
            "8 boolean !x → x",
            "8 constant true → false"
        ]
    );
}

#[test]
fn rust_has_the_natural_equivalents_and_skips_what_would_not_parse() {
    let text = "impl Money {\n    fn add(&self, a: u32) -> u32 {\n        if a > 0 && !self.flag { return a + 10u32; }\n        if let Some(v) = self.x { v; }\n        let n = [0u8; 4];\n        self.sync();\n        println!(\"{}\", 1 + 1);\n        let r = 0x10 + 1_000;\n        let f = 1.5f32;\n        true\n    }\n}\n";
    let langs = Languages::core();
    let source = Source::parse(langs.for_path("m.rs").unwrap(), "m.rs", text).unwrap();
    let generated = source.mutants("Money.add").unwrap();
    let got: Vec<String> = generated.mutants.iter().map(|m| format!("{} {} {}", m.line, m.operator, m.description)).collect();
    assert_eq!(
        got,
        [
            "3 condition condition → !condition",
            "3 boolean && → ||",
            "3 compare > → >=",
            "3 constant 0 → 1",
            "3 boolean !x → x",
            "3 arithmetic + → -",
            "3 constant 10u32 → 11u32",
            "5 constant 0u8 → 1u8",
            "5 constant 4 → 5",
            "6 statement remove the call self.sync",
            "8 arithmetic + → -",
            "8 constant 0x10 → 17",
            "8 constant 1_000 → 1001",
            "9 constant 1.5f32 → 2.5f32",
            "10 constant true → false"
        ]
    );
    assert_eq!(generated.skipped, 1, "negating an `if let` does not parse");
    assert!(generated.mutants.iter().find(|m| m.operator == "statement").unwrap().apply(text).contains("        {}\n"));
}

fn tree(files: &[(&str, &str)]) -> Tree {
    files.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
}

fn declared(path: &str, functions: &[&str]) -> Vec<Declared> {
    let make = |f: &&str| Declared { path: path.into(), function: f.to_string(), invariant: "stock".into(), test: "run".into() };
    functions.iter().map(make).collect()
}

fn run(plan: &forjen_static::mutate::Plan) -> BTreeSet<String> {
    plan.run.iter().map(|p| format!("{}{}", p.entity, p.via.as_ref().map(|v| format!(" via {v}")).unwrap_or_default())).collect()
}

const TWO: &str = "def take(stock, qty):\n    return stock - qty\n\n\ndef ident(x):\n    return x\n";

#[test]
fn without_a_base_every_declared_function_runs() {
    let langs = Languages::core();
    let plan = make_plan(&langs, &declared("a.py", &["take", "ident"]), &tree(&[("a.py", TWO)]), None);
    assert_eq!(run(&plan), BTreeSet::from(["take".to_string(), "ident".to_string()]));
    assert!(plan.missing.is_empty());
}

#[test]
fn with_a_base_only_the_functions_the_change_edits_run() {
    let langs = Languages::core();
    let head = tree(&[("a.py", &TWO.replace("return x", "return x + 0"))]);
    let plan = make_plan(&langs, &declared("a.py", &["take", "ident"]), &head, Some(&tree(&[("a.py", TWO)])));
    assert_eq!(run(&plan), BTreeSet::from(["ident".to_string()]));
    let untouched = make_plan(&langs, &declared("a.py", &["take", "ident"]), &tree(&[("a.py", TWO)]), Some(&tree(&[("a.py", TWO)])));
    assert!(untouched.run.is_empty());
    let added = make_plan(&langs, &declared("a.py", &["take", "ident"]), &tree(&[("a.py", TWO)]), Some(&tree(&[])));
    assert_eq!(added.run.len(), 2, "every function of a new file is edited");
}

#[test]
fn a_declared_function_that_left_its_path_is_missing() {
    let langs = Languages::core();
    let head = tree(&[("a.py", "def other():\n    return 1\n"), ("b.py", TWO)]);
    let plan = make_plan(&langs, &declared("a.py", &["take"]), &head, Some(&tree(&[("a.py", TWO)])));
    assert!(plan.run.is_empty());
    let gone = &plan.missing[0];
    assert_eq!((gone.path.as_str(), gone.entity.as_str(), gone.invariant.as_str()), ("a.py", "take", "stock"));
    assert_eq!(gone.message, "critical function take left a.py (moved, renamed or deleted): update mutation.targets in the same change");
    let deleted = make_plan(&langs, &declared("a.py", &["take"]), &tree(&[]), Some(&tree(&[("a.py", TWO)])));
    assert_eq!(deleted.missing.len(), 1);
    let never = make_plan(&langs, &declared("a.py", &["nope"]), &tree(&[("a.py", TWO)]), Some(&tree(&[("a.py", TWO)])));
    assert_eq!(run(&never), BTreeSet::from(["nope".to_string()]), "a function on neither side is left to fail when run");
}

const GUARDED: &str = "def guard(stock, qty):\n    if qty > stock:\n        raise ValueError('short')\n\n\ndef check(stock, qty):\n    guard(stock, qty)\n\n\nclass Stock:\n    def take(self, stock, qty):\n        check(stock, qty)\n        self.audit(qty)\n        return Stock.price(qty)\n\n    def audit(self, qty):\n        return qty\n\n    @staticmethod\n    def price(qty):\n        return qty\n\n\ndef unrelated():\n    return 1\n";

#[test]
fn a_changed_helper_a_declared_function_calls_runs_with_its_declarations_test() {
    let langs = Languages::core();
    let head = tree(&[("a.py", &GUARDED.replace("qty > stock", "qty > stock + 1").replace("return qty\n\n    @", "return qty + 0\n\n    @"))]);
    let plan = make_plan(&langs, &declared("a.py", &["Stock.take"]), &head, Some(&tree(&[("a.py", GUARDED)])));
    assert_eq!(run(&plan), BTreeSet::from(["guard via Stock.take".to_string(), "Stock.audit via Stock.take".to_string()]), "{:?}", plan.run);
    assert!(plan.run.iter().all(|p| p.test == "run" && p.invariant == "stock"));
}

#[test]
fn unchanged_helpers_and_unrelated_functions_do_not_run() {
    let langs = Languages::core();
    let head = tree(&[("a.py", &GUARDED.replace("return 1", "return 2"))]);
    let plan = make_plan(&langs, &declared("a.py", &["Stock.take"]), &head, Some(&tree(&[("a.py", GUARDED)])));
    assert!(plan.run.is_empty(), "{:?}", plan.run);
}

#[test]
fn helpers_are_followed_three_calls_and_no_further() {
    let langs = Languages::core();
    let chain = "def a():\n    b()\n\n\ndef b():\n    c()\n\n\ndef c():\n    d()\n\n\ndef d():\n    e()\n\n\ndef e():\n    return 1\n";
    let head = tree(&[("a.py", &chain.replace("return 1", "return 2"))]);
    let far = make_plan(&langs, &declared("a.py", &["a"]), &head, Some(&tree(&[("a.py", chain)])));
    assert!(far.run.is_empty(), "e is four calls from a");
    let head = tree(&[("a.py", &chain.replace("e()\n\n\ndef e", "e()  # edited\n\n\ndef e"))]);
    let near = make_plan(&langs, &declared("a.py", &["a"]), &head, Some(&tree(&[("a.py", chain)])));
    assert_eq!(run(&near), BTreeSet::from(["d via a".to_string()]), "d is three calls from a");
}

#[test]
fn calls_resolve_through_receivers_of_each_language() {
    let langs = Languages::core();
    let callees = |path: &str, text: &str, function: &str| {
        let source = Source::parse(langs.for_path(path).unwrap(), path, text).unwrap();
        source.callees(function)
    };
    let rust = "struct S;\nimpl S {\n    fn a(&self) { self.b(); Self::c(); S::d(); other::e(); x.b().f(); }\n    fn b(&self) {}\n    fn c() {}\n    fn d() {}\n    fn f() {}\n}\n";
    assert_eq!(callees("m.rs", rust, "S.a"), ["S.b", "S.c", "S.d"]);
    let ts = "class K {\n  a() { this.b(); K.c(); helper(); obj.b(); }\n  b() {}\n  static c() {}\n}\nfunction helper() {}\n";
    assert_eq!(callees("m.ts", ts, "K.a"), ["K.b", "K.c", "helper"]);
    assert!(callees("m.ts", ts, "nope").is_empty());
}
