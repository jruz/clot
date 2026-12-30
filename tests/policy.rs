use clot::{Value, compile, invoke};

#[test]
fn run_frozen_workloads_without_recompilation() {
    for workload in ["stop", "ui"] {
        let root = format!("tests/fixtures/benchmarks/{workload}");
        let file = format!("{root}/policy.clot");
        let policy = std::fs::read_to_string(&file).unwrap();
        let program = compile(&file, &policy).unwrap();
        let input = std::fs::read_to_string(format!("{root}/input.json")).unwrap();
        let expected = std::fs::read_to_string(format!("{root}/expected.json")).unwrap();
        for _ in 0..3 {
            let result = invoke(&program, "evaluate", vec![Value::Text(input.clone())]).unwrap();
            assert_eq!(result, Value::Text(expected.trim_end().to_owned()));
        }
    }
}

#[test]
fn reject_mismatched_calls_and_transitive_effects() {
    let source = r#"
fn child() { "not allowed" | print }
pub fn entry() { child() }
pub fn id(value: String) -> String { value }
"#;
    let program = compile("policy.clot", source).unwrap();
    assert!(invoke(&program, "entry", vec![]).is_err());
    assert!(invoke(&program, "id", vec![Value::Bool(true)]).is_err());
    assert!(invoke(&program, "id", vec![]).is_err());
}

#[test]
fn errors_point_to_the_original_token() {
    let source = "type Row { name: String } fn main() { Row { name: true } }";
    let diagnostic = compile("row.clot", source).unwrap_err();
    assert_eq!(&*diagnostic.span.file, "row.clot");
    assert_eq!(diagnostic.span.start, source.find("true").unwrap());
    let source = "fn main() { match true { true 1, false => 2 } }";
    let diagnostic = compile("branch.clot", source).unwrap_err();
    assert_eq!(diagnostic.span.start, source.find('1').unwrap());
}

#[test]
fn preserve_in_flight_calls_and_rollback() {
    use clot::snapshot;
    let source = r#"pub fn value() -> String { "first" }"#;
    let store = snapshot::store("app.clot", source, "value").unwrap();
    let previous = snapshot::current(&store);
    snapshot::replace(&store, &source.replace("first", "second")).unwrap();
    assert!(snapshot::replace(&store, "not valid").is_err());
    assert_eq!(
        snapshot::invoke(&store, vec![]).unwrap(),
        Value::Text("second".into())
    );
    assert_eq!(
        invoke(&previous, "value", vec![]).unwrap(),
        Value::Text("first".into())
    );
    assert!(snapshot::rollback(&store));
    assert_eq!(
        snapshot::invoke(&store, vec![]).unwrap(),
        Value::Text("first".into())
    );
}

#[test]
fn canonical_format_is_stable() {
    for path in [
        "tasks.clot",
        "examples/dns.clot",
        "examples/ip-info.clot",
        "examples/readiness.clot",
        "examples/twilio-inventory.clot",
        "examples/updates.clot",
        "examples/flac-to-mp3.clot",
    ] {
        let source = std::fs::read_to_string(path).unwrap();
        let once = clot::format::format(&source).unwrap();
        let twice = clot::format::format(&once).unwrap();
        assert_eq!(once, twice, "{path}");
    }
}
