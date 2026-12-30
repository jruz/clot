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
fn inspect_http_redirect_without_following_it() {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let path = std::env::temp_dir().join(format!("http-{}.clot", std::process::id()));
    fs::write(
        &path,
        format!(
            r#"fn main() {{
  let response = http_request("GET", "http://{address}/", "", [], 3000)?
  let status = response.status | print
  response.body | print
}}"#
        ),
    )
    .unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        for line in BufReader::new(&stream).lines() {
            if line.unwrap().is_empty() {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 302 Found\r\nLocation: /next\r\nContent-Length: 4\r\n\r\nhere")
            .unwrap();
    });
    let result = output(&["run", path.to_str().unwrap()]);
    server.join().unwrap();
    fs::remove_file(path).unwrap();
    assert_eq!(result, "302\nhere\n");
}

#[test]
fn adjacent_worker_requests_remain_ordered() {
    for flag in [false, true] {
        let mut args = vec![
            "worker",
            "tests/fixtures/benchmarks/stop/policy.clot",
            "evaluate",
        ];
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
    let module = "tests/fixtures/benchmarks/stop/policy.clot";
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
