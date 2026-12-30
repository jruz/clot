use crate::model::{Diagnostic, Failure, Outcome, Span, Value, error};
use crate::runtime::Runtime;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};
use std::thread;
use std::time::{Duration, Instant};

struct Completed {
    value: Value,
    calls: Vec<(String, Vec<Value>)>,
}

pub fn map(
    items: Vec<Value>,
    jobs: usize,
    timeout_ms: u64,
    settled: bool,
    runtime: &mut Runtime,
    run: impl Fn(Value, &mut Runtime) -> Outcome + Sync,
) -> Outcome {
    if jobs == 0 {
        return Err(error(&Span::default(), "job count must be positive").into());
    }
    let workers = jobs.min(items.len());
    let mut results = Vec::with_capacity(items.len());
    results.resize_with(items.len(), || None);
    let queue = Mutex::new(items.into_iter().zip(&mut results).enumerate());
    let mut context = runtime.clone();
    context.calls.clear();
    context.hits = runtime.hits.as_ref().map(|_| Default::default());
    context.cancelled = Default::default();
    let hits = Mutex::new(&mut runtime.hits);
    let timeout = Duration::from_millis(timeout_ms);
    schedule(workers, &context.cancelled, || {
        let next = queue.lock().unwrap().next();
        let Some((index, (item, slot))) = next else {
            return Ok(false);
        };
        if runtime.cancelled.load(Ordering::Acquire) {
            return Err(Failure::Raised(error(&Span::default(), "cancelled"), 1));
        }
        let mut job = context.clone();
        let outcome = execute(&mut job, timeout, item, &run);
        if let Some(covered) = job.hits
            && let Some(all) = hits.lock().unwrap().as_mut()
        {
            all.extend(covered);
        }
        let value = resolve(index, settled, outcome)?;
        *slot = Some(Completed {
            value,
            calls: job.calls,
        });
        Ok(true)
    })?;
    let mut output = Vec::with_capacity(results.len());
    for result in results {
        let completed = result.expect("all jobs joined without failure");
        runtime.calls.extend(completed.calls);
        output.push(completed.value);
    }
    Ok(Value::List(output))
}

fn schedule(
    workers: usize,
    cancelled: &AtomicBool,
    next: impl Fn() -> Result<bool, Failure> + Sync,
) -> Result<(), Failure> {
    let failure = OnceLock::new();
    let worker = || {
        while !cancelled.load(Ordering::Acquire) {
            match next() {
                Ok(true) => continue,
                Ok(false) => break,
                Err(err) => {
                    failure.get_or_init(|| err);
                    cancelled.store(true, Ordering::Release);
                    break;
                }
            }
        }
    };
    thread::scope(|scope| {
        for _ in 0..workers {
            if cancelled.load(Ordering::Acquire) {
                break;
            }
            if let Err(err) = thread::Builder::new().spawn_scoped(scope, &worker) {
                cancelled.store(true, Ordering::Release);
                return Err(error(
                    &Span::default(),
                    format!("cannot start worker: {err}"),
                ));
            }
        }
        Ok(())
    })?;
    match failure.into_inner() {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

fn execute(
    job: &mut Runtime,
    timeout: Duration,
    item: Value,
    run: &impl Fn(Value, &mut Runtime) -> Outcome,
) -> Outcome {
    let now = Instant::now();
    let deadline = now + timeout;
    let deadline = job.deadline.map_or(deadline, |parent| parent.min(deadline));
    job.deadline = Some(deadline);
    if now < deadline {
        let outcome = run(item, job);
        match outcome {
            Err(_) | Ok(Value::Err(..)) => return outcome,
            Ok(_) if Instant::now() < deadline => return outcome,
            _ => {}
        }
    }
    Err(Failure::Raised(error(&Span::default(), "timed out"), 1))
}

fn indexed(index: usize, mut diagnostic: Diagnostic) -> Diagnostic {
    diagnostic.message = format!("job {index}: {}", diagnostic.message);
    diagnostic
}

fn resolve(index: usize, settled: bool, outcome: Outcome) -> Outcome {
    match outcome {
        Ok(Value::Err(d, code)) | Err(Failure::Raised(d, code)) => {
            let diagnostic = indexed(index, d);
            if settled {
                Ok(Value::Err(diagnostic, code))
            } else {
                Err(Failure::Raised(diagnostic, code))
            }
        }
        Err(Failure::Invalid(d)) => Err(Failure::Invalid(indexed(index, d))),
        other => other,
    }
}
