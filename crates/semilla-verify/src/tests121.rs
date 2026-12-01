//! The lowered text of each method form is Rust code (R121-1).

use std::collections::BTreeMap;

use crate::methods::definition_paths;

/// A file of the method form with each method, each one about an item below the module `word`.
const FILE: &str = "/// The intent.
pub fn step(s: &mut Step) {
    s.intent(\"A helper for the first part.\");
}

/// The helper.
fn helper_first(s: &mut Step) {
    s.changed(after::shop::word::fwd, \"x\");
    s.became(before::shop::word::fwd, after::shop::word::run, \"x\");
    s.moved_code((before::shop::word::fwd,), (after::shop::word::fwd, after::shop::word::helper), \"x\");
    s.rewritten(|x: u32| before::shop::word::fwd(x), |x: u32| after::shop::word::fwd(x) + 1, \"x\");
    s.rewritten_in(after::shop::word::fwd, |x: u32| x + 7, |x: u32| x + 9, \"x\");
    s.reshaped(|old: before::shop::word::Pair| after::shop::word::Span { start: old.0, end: old.1 }, \"x\");
    s.added(after::shop::word::helper, \"x\");
    s.removed(before::shop::word::old, \"x\");
    s.changed(|c: &after::shop::word::Cart| c.count, \"x\");
    s.reason_for(\"shop::word::fwd\", \"x\");
}
";

/// The links of each path of the file to an item of the item tree below the second definition of
/// the module (`word#1`), or to the path through a re-export (`inner`) when `made` is false.
fn links(made: bool) -> BTreeMap<String, Option<String>> {
    let lowered = semilla_intent::methods::lower("step.rs", FILE).expect("a file of the method form");
    lowered
        .calls
        .iter()
        .flat_map(|call| call.items.clone())
        .map(|item| {
            let to = if made { "word#1" } else { "inner" };
            let resolved = item.replacen("::word::", &format!("::{to}::"), 1);
            (item, Some(resolved))
        })
        .collect()
}

#[test]
fn the_lowered_text_of_each_method_form_is_rust_code_and_has_no_made_name() {
    let text = definition_paths("step.rs", FILE, &links(true));
    let lowered = semilla_intent::methods::lower("step.rs", FILE).expect("a file of the method form");
    let methods: Vec<&str> = lowered.calls.iter().map(|call| call.method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "intent",
            "changed",
            "became",
            "moved_code",
            "rewritten",
            "rewritten_in",
            "reshaped",
            "added",
            "removed",
            "changed",
            "reason_for"
        ]
    );
    assert!(lowered.findings.is_empty(), "{:?}", lowered.findings);
    // The parser of the workspace reads the full text with no error, and no made name is in it.
    assert!(semilla_intent::methods::is_rust(&text), "{text}");
    assert!(!text.contains("word#1"), "{text}");
    assert!(
        text.contains("#[extract(before::shop::word::fwd, into = after::shop::word::helper)]"),
        "{text}"
    );
    // A text with a made name is not Rust code.
    assert!(!semilla_intent::methods::is_rust("#[change(after::shop::word#1::fwd)]\nfn f() {}\n"));
}

#[test]
fn a_definition_path_of_the_language_still_goes_into_the_lowered_text() {
    let text = definition_paths("step.rs", FILE, &links(false));
    assert!(semilla_intent::methods::is_rust(&text), "{text}");
    assert!(text.contains("#[change(after::shop::inner::fwd, reason = \"x\")]"), "{text}");
    assert!(
        text.contains("#[extract(before::shop::inner::fwd, into = after::shop::inner::helper)]"),
        "{text}"
    );
}

/// [R121-5] A statement with an error gets the data of pass A (the syntax with the records of the
/// compiler); a statement with no error keeps the data of rustc, also for a link that the two
/// statements share.
#[test]
fn a_statement_with_an_error_gets_the_data_of_pass_a_and_the_others_keep_the_data_of_rustc() {
    use crate::astmap::{ClaimCalls, CompiledClaims};
    let written = "/// The step.\nfn step(s: &mut Step) {\n    s.changed(after::shop::f, \"x\");\n    s.changed(after::shop::tests::t, \"y\");\n}\n";
    let text = semilla_intent::methods::full_text("step.rs", written);
    let (heads, _) = semilla_intent::heads::check("step.rs", &text);
    let files = vec![semilla_core::IntentFile {
        path: "step.rs".into(),
        text,
    }];
    let names: Vec<String> = heads.iter().map(|head| head.function.clone()).collect();
    assert_eq!(names.len(), 2, "{names:?}");
    let key = |at: usize| ("step.rs".to_string(), names[at].clone());
    let calls = |name: &str| ClaimCalls {
        calls: [std::collections::BTreeSet::default(), [name.to_string()].into_iter().collect()],
        ..ClaimCalls::default()
    };
    let rustc = CompiledClaims {
        links: [
            ("after::shop::f".to_string(), Some("after::shop::f".to_string())),
            ("after::shop::tests::t".to_string(), None),
        ]
        .into_iter()
        .collect(),
        functions: [(key(0), calls("rustc")), (key(1), calls("broken"))].into_iter().collect(),
        alone: [key(1)].into_iter().collect(),
        ..CompiledClaims::default()
    };
    let syntax = CompiledClaims {
        links: [
            ("after::shop::f".to_string(), Some("after::shop::other".to_string())),
            ("after::shop::tests::t".to_string(), Some("after::shop::tests::t".to_string())),
        ]
        .into_iter()
        .collect(),
        functions: [(key(0), calls("syntax")), (key(1), calls("syntax"))].into_iter().collect(),
        ..CompiledClaims::default()
    };
    let merged = rustc.with_pass_a(&files, &syntax);
    assert_eq!(merged.links["after::shop::tests::t"].as_deref(), Some("after::shop::tests::t"));
    assert_eq!(merged.functions[&key(1)], calls("syntax"));
    // The negative case: the statement with no error keeps the data of rustc.
    assert_eq!(merged.links["after::shop::f"].as_deref(), Some("after::shop::f"));
    assert_eq!(merged.functions[&key(0)], calls("rustc"));
}
