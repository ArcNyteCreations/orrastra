// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs one script of an AI, walled in. Its Python (Monty) is a language of its own without files, network or other programs:
//! all it can reach is the list of tools, and Orrastra looks at every use of one. This process has nothing else, can be
//! ended at any time, and does so itself when memory or time run out. It speaks as host.py does, over the same two pipes.
#![forbid(unsafe_op_in_unsafe_fn)]

use std::borrow::Cow;
use std::io::{BufRead, Write};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use monty::{MontyRun, RunProgress};
use monty_types::{
    CallArgs, CompileOptions, ExcType, MontyException, MontyObject, MontyUuid, NameLookupResult, ObjectRef,
    OsFunctionCall, PrintWriter, PrintWriterCallback, ResourceLimits, ResourceTracker,
};
use orrastra_scene::{Map, Value};

#[global_allocator]
static MEMORY: monty_alloc::LimitedAllocator = monty_alloc::LimitedAllocator;

/// Lists in lists in an answer or a question.
const DEEPEST: usize = 100;

fn main() -> Result<()> {
    let how = std::env::args().nth(1).context("Orrastra starts this program itself")?;
    let Value::Map(how) = Value::read(&how)? else {
        bail!("Orrastra starts this program itself");
    };
    let number = |name| {
        how.get(name)
            .and_then(Value::number)
            .context("Orrastra starts this program itself")
    };
    let (memory, seconds) = (number("memory")? as usize, number("seconds")?);
    shut()?;
    monty_alloc::set_hard_limit(Some(memory + (64 << 20))).map_err(|e| anyhow!(e))?;
    let limits = ResourceLimits {
        max_memory: Some(memory),
        max_feed_duration: Some(Duration::from_secs_f64(seconds)),
        ..ResourceLimits::default()
    };
    let Value::Map(what) = read()? else {
        bail!("There is no script")
    };
    let text = |name| what.text(name).map(|t| t.to_string()).unwrap_or_default();
    let mut out = Out::default();
    say("begin", "".into())?;
    let failed = run(text("run"), &text("name"), limits, &mut out)?;
    out.send()?;
    say(
        "done",
        failed.map_or(Value::Null, |e| why(&e, &text("name"), seconds, memory)),
    )
}

/// Takes from this process what it doesn't need: opening files, writing them, starting programs. The script has no way to ask
/// for any of it; this is for a mistake in the language. On Windows Orrastra does its part from outside (family.rs).
#[cfg(unix)]
fn shut() -> Result<()> {
    for (what, most) in [
        (libc::RLIMIT_NOFILE, 3), // the pipes that are open
        (libc::RLIMIT_FSIZE, 0),
        (libc::RLIMIT_NPROC, 0),
        (libc::RLIMIT_CORE, 0),
    ] {
        let limit = libc::rlimit {
            rlim_cur: most,
            rlim_max: most,
        };
        // SAFETY: only reads `limit`, which lives through the call.
        let did = unsafe { libc::setrlimit(what, &limit) };
        anyhow::ensure!(did == 0, "The wall can't be put up");
    }
    Ok(())
}

#[cfg(windows)]
fn shut() -> Result<()> {
    Ok(())
}

fn say(name: &str, what: Value) -> Result<()> {
    send([(name, what)])
}

fn send<const N: usize>(all: [(&str, Value); N]) -> Result<()> {
    let line = Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect()).write_short() + "\n";
    let mut out = std::io::stdout().lock();
    out.write_all(line.as_bytes())?;
    Ok(out.flush()?)
}

fn read() -> Result<Value> {
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line)?;
    if read == 0 {
        std::process::exit(1); // Orrastra is gone
    }
    Value::read(&line)
}

/// What the script printed and Orrastra has not heard yet.
#[derive(Default)]
struct Out {
    text: String,
    /// When it last said how far it is.
    told: Option<Instant>,
}

impl Out {
    fn send(&mut self) -> Result<()> {
        if !self.text.is_empty() {
            say("print", self.text.as_str().into())?;
            self.text.clear();
        }
        Ok(())
    }

    fn add(&mut self, text: &str) -> Result<(), MontyException> {
        self.text.push_str(text);
        if self.text.len() > 50_000 {
            self.send()
                .map_err(|e| wrong(ExcType::RuntimeError, &format!("{e:#}")))?;
        }
        Ok(())
    }
}

impl PrintWriterCallback for Out {
    fn stdout_write(&mut self, output: Cow<'_, str>) -> Result<(), MontyException> {
        self.add(&output)
    }

    fn stdout_push(&mut self, end: char) -> Result<(), MontyException> {
        self.add(end.encode_utf8(&mut [0; 4]))
    }
}

fn wrong(kind: ExcType, why: &str) -> MontyException {
    MontyException::new(kind, Some(why.into()))
}

/// Runs it to its end. None: it went well.
fn run(code: String, name: &str, limits: ResourceLimits, out: &mut Out) -> Result<Option<MontyException>> {
    let kind = MontyObject::class_type("App", MontyUuid::from_u128(1), true, false, []);
    let app = MontyObject::class_instance(kind, MontyUuid::from_u128(2), []);
    let script = match MontyRun::new(code, name, vec!["app".into()], CompileOptions::default()) {
        Ok(script) => script,
        Err(e) => return Ok(Some(e)),
    };
    let mut now = script.start(vec![app], ResourceTracker::new(limits), PrintWriter::Callback(out));
    loop {
        now = match now {
            Err(e) => return Ok(Some(e)),
            Ok(RunProgress::Complete(_)) => return Ok(None),
            Ok(RunProgress::FunctionCall(call)) => {
                let did = if call.object_id.is_some() {
                    out.send()?;
                    tool(&call.function_name, &call.args, out)?
                } else {
                    Err(wrong(
                        ExcType::NameError,
                        &format!("name '{}' is not defined", call.function_name),
                    ))
                };
                match did {
                    Ok(answer) => call.resume(answer, PrintWriter::Callback(out)),
                    Err(e) => call.resume(e, PrintWriter::Callback(out)),
                }
            }
            Ok(RunProgress::OsCall(call)) => {
                let e = match &call.function_call {
                    OsFunctionCall::Import(import) if ["app", "orrastra"].contains(&&*import.module) => {
                        wrong(ExcType::ImportError, "app is there already, without an import")
                    }
                    OsFunctionCall::Import(import) => wrong(
                        ExcType::ImportError,
                        &format!(
                            "An AI's script has no {}. It has app, and of Python's own math, random, json, re, itertools, \
                             collections, functools, statistics, datetime and the like",
                            import.module
                        ),
                    ),
                    _ => wrong(
                        ExcType::PermissionError,
                        "An AI's script can't reach files, the network, other programs or this PC's settings. All it has is app",
                    ),
                };
                call.resume(e, PrintWriter::Callback(out))
            }
            Ok(RunProgress::NameLookup(name)) => {
                let found = if name.object_id().is_some() {
                    let why = format!(
                        "app has tools and nothing else. Is it app.{}()? app.help() lists them",
                        name.name
                    );
                    NameLookupResult::Error(wrong(ExcType::AttributeError, &why))
                } else {
                    NameLookupResult::Undefined
                };
                name.resume(found, PrintWriter::Callback(out))
            }
            Ok(RunProgress::ResolveFutures(_)) => {
                return Ok(Some(wrong(ExcType::RuntimeError, "Nothing here needs await")));
            }
        };
    }
}

/// Asks Orrastra to use a tool, and gives its answer or why not.
fn tool(name: &str, args: &CallArgs, out: &mut Out) -> Result<Result<MontyObject, MontyException>> {
    let mut given: Vec<ObjectRef> = args.args().collect();
    let mut name = name.to_string();
    let mut inputs = Map::default();
    let word = |v: Option<&ObjectRef>| v.and_then(|v| v.as_str()).map(str::to_string);
    if name == "run" {
        match word(given.first()) {
            Some(tool) => name = tool,
            None => {
                return Ok(Err(wrong(
                    ExcType::TypeError,
                    "Which tool? app.run('move', by=[0, 0, 1])",
                )));
            }
        }
        given.remove(0);
    } else if name == "help" && given.len() == 1 {
        inputs.set("command", word(given.first()).unwrap_or_default().as_str().into());
        given.clear();
    } else if name == "progress" {
        let named = |name: &str| args.kwargs().find(|(n, _)| n.as_str() == Some(name)).map(|(_, v)| v);
        let one = |i: usize, name| given.get(i).cloned().or_else(|| named(name));
        let number = |v: Option<ObjectRef>| v.and_then(|v| v.as_float().or(v.as_int().map(|i| i as f64)));
        let done = [number(one(0, "done")), number(one(1, "total"))].map(Option::unwrap_or_default);
        // the window shows it a few times a second at most
        if out.told.is_none_or(|t| t.elapsed() > Duration::from_millis(30)) || done[0] == done[1] {
            out.told = Some(Instant::now());
            let text = word(one(2, "text").as_ref()).unwrap_or_default();
            send([("progress", done.into()), ("text", text.as_str().into())])?;
        }
        return Ok(Ok(MontyObject::none()));
    }
    if !given.is_empty() {
        let why = format!("Write the inputs with their names. app.help('{name}') lists them");
        return Ok(Err(wrong(ExcType::TypeError, &why)));
    }
    for (input, value) in args.kwargs() {
        let input = input.as_str().unwrap_or_default();
        match given_as(&value, 0) {
            Some(value) => inputs.set(input, value),
            None => {
                let why = format!("{input} can't be a {}", value.type_name());
                return Ok(Err(wrong(ExcType::TypeError, &why)));
            }
        }
    }
    send([("call", name.as_str().into()), ("args", Value::Map(inputs))])?;
    let Value::Map(said) = read()? else {
        bail!("Orrastra says things that make no sense")
    };
    if let Some(why) = said.text("error") {
        return Ok(Err(wrong(ExcType::RuntimeError, why)));
    }
    let answer = said.get("ok").cloned().unwrap_or(Value::Null);
    if let Some(text) = answer.text().filter(|_| name == "help") {
        return Ok(out.add(&format!("{text}\n")).map(|()| MontyObject::none()));
    }
    Ok(Ok(taken(&answer)))
}

/// A value of the script as Orrastra keeps it.
fn given_as(value: &ObjectRef, depth: usize) -> Option<Value> {
    if depth > DEEPEST {
        return None;
    }
    if let Some(yes) = value.as_bool() {
        return Some(yes.into());
    }
    if let Some(i) = value.as_int() {
        return Some(Value::Int(i));
    }
    if let Some(x) = value.as_float() {
        return Some(x.into());
    }
    if let Some(text) = value.as_str() {
        return Some(text.into());
    }
    match value.type_name() {
        "NoneType" => return Some(Value::Null),
        "list" | "tuple" | "set" | "frozenset" => {
            let all: Option<Vec<Value>> = value.items()?.iter().map(|v| given_as(v, depth + 1)).collect();
            return Some(Value::List(all?.into()));
        }
        "dict" => {}
        _ => return None,
    }
    let one = |(name, v): &(ObjectRef, ObjectRef)| Some((name.as_str()?.into(), given_as(v, depth + 1)?));
    Some(Value::Map(value.pairs()?.iter().map(one).collect::<Option<_>>()?))
}

fn taken(value: &Value) -> MontyObject {
    match value {
        Value::Null => MontyObject::none(),
        Value::Bool(yes) => MontyObject::bool(*yes),
        Value::Int(i) => MontyObject::int(*i),
        Value::Real(x) => MontyObject::float(*x),
        Value::Odd(text) => MontyObject::string(&**text),
        Value::Text(text) => MontyObject::string(&**text),
        Value::List(all) => MontyObject::list(all.iter().map(taken)),
        Value::Map(all) => MontyObject::dict(all.iter().map(|(n, v)| (MontyObject::string(&**n), taken(v)))),
    }
}

/// Why it failed, in one line first, and where: as host.py says it.
fn why(e: &MontyException, name: &str, seconds: f64, memory: usize) -> Value {
    let said = e.message().unwrap_or_default();
    let say = match e.exc_type() {
        ExcType::TimeoutError if said.contains("limit exceeded") => {
            format!("It took longer than the {seconds} s an AI's script may take")
        }
        ExcType::MemoryError if said.contains("limit exceeded") => {
            format!(
                "It needed more memory than the {} MB an AI's script may have",
                memory >> 20
            )
        }
        ExcType::RuntimeError => said.to_string(), // a tool said no, in words
        _ => e.summary(),
    };
    let last = e.traceback().last();
    let trace = e.to_string();
    let all = [
        ("say", say.as_str().into()),
        (
            "trace",
            if last.is_some() {
                trace.as_str().into()
            } else {
                "".into()
            },
        ),
        ("file", name.into()),
        ("line", Value::Int(last.map_or(0, |f| f.start.line.into()))),
    ];
    Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect())
}
