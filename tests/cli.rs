use std::fs;
use std::io::Write;
use std::process::{Command, Output, Stdio};

fn command() -> Command {
    Command::new(env!("CARGO_BIN_EXE_clot"))
}
fn pipe(args: &[&str], input: &str) -> Output {
    let mut child = command()
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}
fn output(args: &[&str]) -> String {
    let result = command().args(args).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout).unwrap()
}
#[test]
fn adjacent_worker_requests_remain_ordered() {
    for flag in [false, true] {
        let mut args = vec!["worker", "benchmarks/fixtures/stop/policy.clot", "evaluate"];
        if flag {
            args.push("--serial");
        }
        let reply = pipe(&args, "[]\n[]\n{\"id\":3,\"args\":[\"[]\"]}\n");
        assert!(reply.status.success());
        assert_eq!(reply.stdout, b"[]\n[]\n{\"id\":3,\"result\":\"[]\"}\n");
    }
}
#[test]
fn dns_matches_vm() {
    let path = "examples/dns.clot";
    for input in ["100.64.0.2\n", "192.0.2.77\n"] {
        let direct = pipe(&["run", path], input);
        let vm = pipe(&["vm", path], input);
        assert!(direct.status.success() && vm.status.success());
        assert_eq!(direct.stdout, vm.stdout);
    }
}
#[test]
fn public_api_and_callers() {
    let module = "benchmarks/fixtures/stop/policy.clot";
    assert!(output(&["doc", module, "--html"]).contains("evaluate"));
    assert!(output(&["doc", module, "--json"]).contains("evaluate"));
    let callers = output(&["impact", module, &format!("{module}::decide"), "--json"]);
    assert!(callers.contains("::evaluate"));
}
#[test]
fn reject_conflicts_without_writing() {
    let dir = std::env::temp_dir().join(format!("clot-conflict-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for name in ["base", "ours", "theirs"] {
        fs::write(
            dir.join(format!("{name}.clot")),
            format!("fn main() {{ \"{name}\" }}\n"),
        )
        .unwrap();
    }
    let result = command()
        .current_dir(&dir)
        .args(["merge", "base.clot", "ours.clot", "theirs.clot", "--apply"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert_eq!(
        fs::read_to_string(dir.join("ours.clot")).unwrap(),
        "fn main() { \"ours\" }\n"
    );
    fs::remove_dir_all(dir).unwrap();
}
