use clot::{Program, Value, snapshot};
use serde_json::Value as Json;
use std::{
    env, fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::process::CommandExt,
    process::{self, Child, ChildStdout, Command, Stdio},
    sync::Barrier,
    thread,
    time::{Duration, Instant},
};

const POLICY: &str = "tests/fixtures/benchmarks/stop/policy.clot";
const WORKER: &str = "tests/fixtures/benchmarks/stop/worker.clot";
const LANES: usize = 4;
const ROUNDS: usize = 50;

struct Case {
    event: Json,
    typed: Value,
    decision: Value,
    line: String,
    answer: String,
    packet: Vec<u8>,
    reply: Vec<u8>,
}

fn field(packet: &mut Vec<u8>, text: &str) {
    assert!(text.len() < 32);
    packet.push(0xa0 + text.len() as u8);
    packet.extend(text.as_bytes());
}

fn packet(event: &Json) -> Vec<u8> {
    let mut bytes = b"\x81\xa6Invoke\x92\x00\x81\xa7Request\x81\xa4Stop\x81\xa6Notify\x93".to_vec();
    field(&mut bytes, event["origin"].as_str().unwrap());
    bytes.push(0xce);
    let count = u32::try_from(event["active_subagents"].as_u64().unwrap()).unwrap();
    bytes.extend(count.to_be_bytes());
    field(&mut bytes, event["outcome"].as_str().unwrap());
    bytes
}

fn line(event: &Json) -> String {
    let mut line = serde_json::to_string(std::slice::from_ref(event)).unwrap();
    line.push('\n');
    line
}

fn case(event: Json, decision: String) -> Case {
    let typed = Value::Record(
        [
            (
                "origin".into(),
                Value::Text(event["origin"].as_str().unwrap().into()),
            ),
            (
                "outcome".into(),
                Value::Text(event["outcome"].as_str().unwrap().into()),
            ),
            (
                "active_subagents".into(),
                Value::Int(event["active_subagents"].as_u64().unwrap()),
            ),
        ]
        .into(),
    );
    let mut reply = b"\x81\xa2Ok\x81\xa6Notify".to_vec();
    field(&mut reply, &decision);
    Case {
        line: line(&event),
        packet: packet(&event),
        event,
        typed,
        reply,
        answer: serde_json::to_string(&[&decision]).unwrap(),
        decision: Value::Text(decision),
    }
}

fn fixtures() -> Vec<Case> {
    let events: Vec<Json> =
        serde_json::from_slice(&fs::read("tests/fixtures/benchmarks/stop/input.json").unwrap())
            .unwrap();
    let expected: Vec<String> =
        serde_json::from_slice(&fs::read("tests/fixtures/benchmarks/stop/expected.json").unwrap())
            .unwrap();
    assert_eq!((events.len(), expected.len()), (48, 48));
    events
        .into_iter()
        .zip(expected)
        .map(|(event, decision)| case(event, decision))
        .collect()
}

struct Pipe {
    child: Child,
    output: BufReader<ChildStdout>,
}

fn spawn(command: &mut Command) -> Pipe {
    let mut child = command
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot launch {:?}: {error}", command.get_program()));
    let output = BufReader::new(child.stdout.take().unwrap());
    Pipe { child, output }
}

fn send(pipe: &mut Pipe, data: &[u8]) {
    pipe.child.stdin.as_mut().unwrap().write_all(data).unwrap();
}

fn read_line(pipe: &mut Pipe) -> String {
    let mut line = String::new();
    pipe.output.read_line(&mut line).unwrap();
    assert!(
        line.ends_with('\n'),
        "worker stopped before completing reply"
    );
    line
}

fn finish(mut pipe: Pipe) {
    drop(pipe.child.stdin.take());
    let mut rest = String::new();
    pipe.output.read_to_string(&mut rest).unwrap();
    assert!(pipe.child.wait().unwrap().success());
    assert!(rest.trim().is_empty(), "unexpected trailing output");
}

fn gleam(binary: &str, modules: &str) -> (Pipe, Pipe) {
    let mut compiler = spawn(Command::new(binary).arg0("pank-gleam").arg("compile"));
    send(&mut compiler, modules.as_bytes());
    let report: Json = serde_json::from_str(&read_line(&mut compiler)).unwrap();
    assert!(report.get("Ok").is_some(), "Gleam compile failed");
    let image = read_line(&mut compiler);
    let mut worker = spawn(Command::new(binary).arg0("pank-gleam"));
    send(&mut worker, b"\x81\xa4Load\x00");
    send(&mut worker, image.as_bytes());
    assert_eq!(read_line(&mut worker).trim(), r#"{"Ok":null}"#);
    (compiler, worker)
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Typed(&'a str),
    Json(&'a str),
    Rust(&'a str),
    Blood(&'a str),
    Gleam(&'a str, &'a str),
}

enum Resident {
    Typed(Program),
    Json(Program),
    Rust(Pipe),
    Blood(Pipe),
    Gleam(Pipe, Pipe),
}

fn start(mode: Mode) -> Resident {
    match mode {
        Mode::Typed(source) => Resident::Typed(clot::compile(POLICY, source).unwrap()),
        Mode::Json(source) => Resident::Json(clot::compile(POLICY, source).unwrap()),
        Mode::Rust(binary) => Resident::Rust(spawn(
            Command::new(binary).args(["worker", POLICY, "evaluate", "--serial"]),
        )),
        Mode::Blood(binary) => Resident::Blood(spawn(Command::new(binary).arg(WORKER))),
        Mode::Gleam(binary, modules) => {
            let (compiler, worker) = gleam(binary, modules);
            Resident::Gleam(compiler, worker)
        }
    }
}

fn shutdown(worker: Resident) {
    match worker {
        Resident::Blood(mut pipe) => {
            send(&mut pipe, b"quit\n");
            finish(pipe);
        }
        Resident::Rust(pipe) => finish(pipe),
        Resident::Gleam(compiler, pipe) => {
            finish(pipe);
            finish(compiler);
        }
        Resident::Typed(_) | Resident::Json(_) => (),
    }
}

fn call(worker: &mut Resident, case: &Case) -> Duration {
    match worker {
        Resident::Typed(program) => {
            let args = vec![case.typed.clone()];
            let now = Instant::now();
            let value = clot::invoke(program, "decide", args).unwrap();
            let elapsed = now.elapsed();
            assert_eq!(value, case.decision);
            elapsed
        }
        Resident::Json(program) => {
            let args = vec![Value::Text(case.line.trim_end().into())];
            let now = Instant::now();
            let value = clot::invoke(program, "evaluate", args).unwrap();
            let elapsed = now.elapsed();
            assert_eq!(value, Value::Text(case.answer.clone()));
            elapsed
        }
        Resident::Rust(pipe) | Resident::Blood(pipe) => {
            let now = Instant::now();
            send(pipe, case.line.as_bytes());
            let line = read_line(pipe);
            let elapsed = now.elapsed();
            assert_eq!(line.strip_suffix('\n').unwrap(), case.answer);
            elapsed
        }
        Resident::Gleam(_, pipe) => {
            let mut size = [0; 4];
            let now = Instant::now();
            send(pipe, &case.packet);
            pipe.output.read_exact(&mut size).unwrap();
            assert_eq!(u32::from_be_bytes(size) as usize, case.reply.len());
            let mut reply = vec![0; case.reply.len()];
            pipe.output.read_exact(&mut reply).unwrap();
            let elapsed = now.elapsed();
            assert_eq!(reply, case.reply);
            elapsed
        }
    }
}

fn peak_kib(pid: u32) -> u64 {
    let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap();
    let peak = status
        .lines()
        .find_map(|s| s.strip_prefix("VmHWM:"))
        .unwrap();
    peak.split_whitespace().next().unwrap().parse().unwrap()
}

fn memory(worker: &Resident) -> String {
    match worker {
        Resident::Typed(_) | Resident::Json(_) => format!("host {}", peak_kib(process::id())),
        Resident::Rust(p) | Resident::Blood(p) => format!("worker {}", peak_kib(p.child.id())),
        Resident::Gleam(c, w) => format!(
            "worker {}; compiler {}",
            peak_kib(w.child.id()),
            peak_kib(c.child.id())
        ),
    }
}

fn concurrent(mode: Mode, cases: &[Case]) -> f64 {
    let workers: Vec<_> = (0..LANES)
        .map(|_| {
            let mut worker = start(mode);
            for case in cases {
                call(&mut worker, case);
            }
            worker
        })
        .collect();
    let ready = Barrier::new(LANES + 1);
    let gate = Barrier::new(LANES + 1);
    let elapsed = thread::scope(|scope| {
        let handles: Vec<_> = workers
            .into_iter()
            .map(|mut worker| {
                let gate = &gate;
                let ready = &ready;
                scope.spawn(move || {
                    ready.wait();
                    gate.wait();
                    for case in cases.iter().cycle().take(ROUNDS * cases.len()) {
                        call(&mut worker, case);
                    }
                    (Instant::now(), worker)
                })
            })
            .collect();
        ready.wait();
        let now = Instant::now();
        gate.wait();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let last = results.iter().map(|(t, _)| *t).max().unwrap();
        for (_, worker) in results {
            shutdown(worker);
        }
        last - now
    });
    (LANES * ROUNDS * cases.len()) as f64 / elapsed.as_secs_f64()
}

fn stats(mut samples: Vec<Duration>) -> String {
    samples.sort_unstable();
    let n = samples.len();
    let p = |pct: usize| samples[(pct * n).div_ceil(100) - 1].as_secs_f64() * 1e6;
    format!("n={n} p50={:.3} p95={:.3}", p(50), p(95))
}

fn measure(mode: Mode, cases: &[Case]) -> String {
    let mut cold = Vec::new();
    for case in cases {
        let now = Instant::now();
        let mut worker = start(mode);
        let startup = now.elapsed();
        cold.push(startup + call(&mut worker, case));
        shutdown(worker);
    }
    let mut worker = start(mode);
    for case in cases {
        call(&mut worker, case);
    }
    let warm = cases
        .iter()
        .cycle()
        .take(ROUNDS * cases.len())
        .map(|case| call(&mut worker, case))
        .collect();
    let peak = memory(&worker);
    shutdown(worker);
    let rate = concurrent(mode, cases);
    format!(
        "cold {} | warm {} | {rate:.0} calls/s | peak KiB {peak}",
        stats(cold),
        stats(warm)
    )
}

fn codecs(cases: &[Case]) -> String {
    let mut json = Vec::new();
    let mut msgpack = Vec::new();
    for case in cases.iter().cycle().take(ROUNDS * cases.len()) {
        let now = Instant::now();
        let encoded = line(&case.event);
        json.push(now.elapsed());
        assert_eq!(encoded, case.line);
        let now = Instant::now();
        let encoded = packet(&case.event);
        msgpack.push(now.elapsed());
        assert_eq!(encoded, case.packet);
    }
    format!(
        "request encode JSON {} | MessagePack {}",
        stats(json),
        stats(msgpack)
    )
}

fn reload(source: &str, cases: &[Case]) -> String {
    let store = snapshot::store(POLICY, source, "decide").unwrap();
    let alternate = source.replace("\"Notify\"", "\"Skip\"");
    assert_ne!(alternate, source);
    let broken = format!("{source}\nfn invalid(");
    let mut accepted = Vec::new();
    let mut rejected = Vec::new();
    for i in 0..cases.len() {
        let edit = if i % 2 == 0 { &alternate } else { source };
        let now = Instant::now();
        snapshot::replace(&store, edit).unwrap();
        accepted.push(now.elapsed());
        let now = Instant::now();
        let result = snapshot::replace(&store, &broken);
        rejected.push(now.elapsed());
        result.unwrap_err();
        for case in cases {
            let value = snapshot::invoke(&store, vec![case.typed.clone()]).unwrap();
            if i % 2 == 0 {
                assert_eq!(value, Value::Text("Skip".into()));
            } else {
                assert_eq!(value, case.decision);
            }
        }
    }
    format!(
        "Rust snapshot accepted {} | rejected {}",
        stats(accepted),
        stats(rejected)
    )
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [rust, blood, pank, file] = args.as_slice() else {
        eprintln!(
            "usage (repo root): runtime_bench RUST_CLOT BLOOD_CLOT PANK GLEAM_MODULES.json\nUse absolute executable paths and a JSON array of name/source objects for pank/stop, stop and pank_entry."
        );
        process::exit(2);
    };
    let cases = fixtures();
    let source = fs::read_to_string(POLICY).unwrap();
    let modules: Vec<Json> = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    let modules = serde_json::to_string(&modules).unwrap() + "\n";
    let modes = [
        ("Rust direct typed", Mode::Typed(&source)),
        ("Rust direct JSON", Mode::Json(&source)),
        ("Rust serial IPC JSON", Mode::Rust(rust)),
        ("Blood IPC JSON", Mode::Blood(blood)),
        ("Gleam IPC MessagePack", Mode::Gleam(pank, &modules)),
    ];
    let reports: Vec<_> = modes
        .into_iter()
        .map(|(name, mode)| (name, measure(mode, &cases)))
        .collect();
    let serialization = codecs(&cases);
    let reload = reload(&source, &cases);
    println!(
        "48 stop cases passed. Latency in us; cold through first reply, warm excludes client encoding. {LANES} concurrent residents. Host peak is cumulative."
    );
    for (name, report) in reports {
        println!("{name:22} {report}");
    }
    println!("{serialization}\n{reload}");
}
