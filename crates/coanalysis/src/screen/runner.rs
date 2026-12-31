//! Feeds the request files to the `claude` program, one process for each call
//! (`PROTOCOL-MODEL-SCREEN.md` section 9).
//!
//! # What a call is given
//!
//! The frozen prompt replaces the program's own, and the item is the message. The
//! flags switch off tools, MCP servers, skills, commands, hooks, memory, settings and
//! instruction files. What the program adds all the same is constant: a line on what
//! it is, a billing line, a block on the working folder, system, model and date, a
//! block naming the account that makes the call, and a line of the provider.
//!
//! # What is checked
//!
//! Every call prints its events, and [`read_stream`] reads all of them. A tool, a
//! server, a skill, a command, a hook, a memory folder, another program version or any
//! event that is not known ends the run **for good**, and with it the screen. So
//! does an input much larger than the request explains. An answer from another model
//! than the one asked, or in more than one turn, is a failed call.
//!
//! Nothing here knows the key or the snapshot. No error message quotes a reply.

use std::collections::{BTreeMap, VecDeque};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::calls::{digest, file, Answer, Model, Request};
use super::flow::{is_private, parsed, pretty, read, write};
use super::{own, Error};

/// The folder in which every call runs: always the same, always empty, outside every
/// repository, and of this user alone. Its path is part of what a model sees, so it stays
/// although others can guess it.
pub const FOLDER: &str = "/tmp/reading-room";
/// Tries of one call. The request never changes, and only a failure to get any answer
/// leads to another try.
pub const TRIES: u32 = 3;
/// Failed calls in a row that end a run.
const MOST_FAILURES: u32 = 5;
/// Longest time of one try. Frozen, because a yes takes a model longer than a no.
pub const TIMEOUT: Duration = Duration::from_secs(300);
/// Time after which a folder that is not as it must be is looked at once more.
const SHORT_WAIT: Duration = Duration::from_millis(200);
/// A call may take in one token for so many bytes of its request beyond the context.
const BYTES_PER_TOKEN: usize = 2;
/// What the outcome of a call that was given more than its request begins with.
const BREACH: &str = "breach: ";

/// The flags of every call, after `-p --model <id>` and before the prompt.
const FLAGS: [&str; 17] = [
    "--safe-mode",
    "--restricted",
    "--strict-mcp-config",
    "--disable-slash-commands",
    "--no-session-persistence",
    "--no-chrome",
    "--effort",
    "medium",
    "--output-format",
    "stream-json",
    "--verbose",
    "--include-hook-events",
    "--tools",
    "",
    "--setting-sources",
    "",
    "--system-prompt",
];
/// Variables that are set. Every one is documented by the program's maker.
const SET: [(&str, &str); 6] = [
    ("CLAUDE_CODE_DISABLE_ATTACHMENTS", "1"),
    ("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "1"),
    ("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"),
    ("CLAUDE_CODE_DISABLE_REFUSAL_FALLBACK", "1"),
    ("CLAUDE_CODE_MAX_RETRIES", "0"),
    ("DISABLE_AUTOUPDATER", "1"),
];
/// Variables that are passed on if they are there. No other one is.
const PASSED_ON: [&str; 8] = [
    "HOME",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "PATH",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];
/// Parts of the first event that must be empty lists.
const EMPTY: [&str; 5] = [
    "tools",
    "mcp_servers",
    "skills",
    "slash_commands",
    "additional_directories",
];
/// Parts of the first event that must be missing or null.
const ABSENT: [&str; 2] = ["memory_paths", "messaging_socket_path"];
/// Parts whose values are frozen with the rest.
const SHAPE: [&str; 5] = [
    "agents",
    "apiKeySource",
    "output_style",
    "permissionMode",
    "plugins",
];

/// The context of a call as it is frozen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Context {
    /// The version of the program.
    pub version: String,
    /// The model ids.
    pub models: Vec<String>,
    /// The flags, but for the model and the prompt.
    pub flags: Vec<String>,
    /// The variables that are set.
    pub set: BTreeMap<String, String>,
    /// The names of those passed on.
    pub passed_on: Vec<String>,
    /// The working folder.
    pub folder: String,
    /// SHA-256 of what the first event says of tools, servers, skills, commands,
    /// memory, agents, plugins and style.
    pub shape: String,
    /// Longest time of one try, in seconds.
    pub timeout_seconds: u64,
    /// Tries of one call.
    pub tries: u32,
    /// Failed calls in a row that end a run.
    pub most_failures: u32,
    /// Bytes of a request for each token that it may take beyond the context.
    pub bytes_per_token: usize,
    /// Most tokens that a call about [`probe_request`] took in, of any model.
    pub tokens: u64,
}

impl Context {
    fn new(version: &str, shape: &str, tokens: u64) -> Self {
        Self {
            version: version.to_owned(),
            models: Model::ALL.map(|m| m.id().to_owned()).to_vec(),
            flags: FLAGS.map(str::to_owned).to_vec(),
            set: SET.map(|(k, v)| (k.to_owned(), v.to_owned())).into(),
            passed_on: PASSED_ON.map(str::to_owned).to_vec(),
            folder: FOLDER.to_owned(),
            shape: shape.to_owned(),
            timeout_seconds: TIMEOUT.as_secs(),
            tries: TRIES,
            most_failures: MOST_FAILURES,
            bytes_per_token: BYTES_PER_TOKEN,
            tokens,
        }
    }

    /// Whether the flags, variables, models, folder and limits are those of this program.
    /// How many calls run at a time is no part of it: each is a process of its own that
    /// knows of no other, so it changes only how long the run takes.
    #[must_use]
    pub fn is_of_this_program(&self) -> bool {
        *self == Self::new(&self.version, &self.shape, self.tokens)
    }

    /// One for simulated answers, where no program is called.
    #[must_use]
    pub fn none() -> Self {
        Self::new("none", "none", 0)
    }
}

/// Why a call has no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// No answer arrived. The same request may be tried again.
    Transport(String),
    /// An answer arrived that does not count. It is not tried again.
    Refused(String),
    /// The account may make no more calls for now. The call stays open.
    Limit,
    /// The model was given more than the request. The run ends.
    Breach(String),
}

impl Trouble {
    fn text(&self) -> String {
        match self {
            Self::Transport(why) => format!("no answer: {why}"),
            Self::Refused(why) => format!("refused: {why}"),
            Self::Limit => "stopped: the account is at its limit".to_owned(),
            Self::Breach(why) => format!("{BREACH}{why}"),
        }
    }
}

/// What the stream of a good call says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    /// The version of the program.
    pub version: String,
    /// The digest of the shape of the first event.
    pub shape: String,
    /// Tokens taken in.
    pub tokens: u64,
    /// The reply.
    pub reply: String,
}

fn breach<T>(why: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Breach(why.into()))
}

/// The version and the shape of the first event, if it shows an empty context.
fn first_event(event: &Value) -> Result<(String, String), Trouble> {
    for name in EMPTY {
        if event[name].as_array().is_none_or(|list| !list.is_empty()) {
            return breach(format!("{name} is not empty"));
        }
    }
    for name in ABSENT {
        if !event[name].is_null() {
            return breach(format!("{name} is there"));
        }
    }
    let Some(version) = event["claude_code_version"].as_str() else {
        return breach("the program gives no version");
    };
    let shape: BTreeMap<&str, &Value> = EMPTY
        .iter()
        .chain(&SHAPE)
        .map(|&name| (name, &event[name]))
        .collect();
    let shape = digest(&json!(shape).to_string());
    Ok((version.to_owned(), shape))
}

/// Whether an event only counts how much the model has thought, and holds no text.
fn is_a_counter(event: &Value) -> bool {
    let known = |(name, value): (&String, &Value)| match name.as_str() {
        "type" | "subtype" | "session_id" | "uuid" | "written_at" => true,
        "estimated_tokens" | "estimated_tokens_delta" => value.is_number(),
        _ => false,
    };
    event
        .as_object()
        .is_some_and(|parts| parts.iter().all(known))
}

/// Read every event of a call to `model`.
///
/// # Errors
/// The [`Trouble`], a breach before anything else.
pub fn read_stream(stream: &str, model: &str) -> Result<Heard, Trouble> {
    let mut first = None;
    let mut result = None;
    let mut trouble = None;
    let mut limited = false;
    for line in stream.lines().filter(|line| !line.trim().is_empty()) {
        let Ok(event) = serde_json::from_str::<Value>(line) else {
            trouble = Some(Trouble::Transport("the output is not JSON".into()));
            continue;
        };
        let kind = event["type"].as_str().unwrap_or_default();
        match (kind, event["subtype"].as_str().unwrap_or_default()) {
            ("system", "init") if first.is_none() => first = Some(first_event(&event)?),
            ("system", "api_retry" | "api_error") => {}
            ("system", "thinking_tokens") if is_a_counter(&event) => {}
            ("rate_limit_event", _) => {
                limited |= event["rate_limit_info"]["status"] == "rejected";
            }
            ("assistant", _) => {
                let parts = event["message"]["content"].as_array();
                let known = |part: &Value| {
                    let kind = part["type"].as_str().unwrap_or_default();
                    ["text", "thinking", "redacted_thinking"].contains(&kind)
                };
                if !parts.is_some_and(|parts| parts.iter().all(known)) {
                    return breach("the model did more than write");
                }
            }
            ("result", _) if result.is_none() => result = Some(event),
            (kind, sort) => return breach(format!("an event {kind} {sort}")),
        }
    }
    if let Some(result) = &result {
        limited |= result["api_error_status"] == 429;
    }
    if limited {
        return Err(Trouble::Limit);
    }
    if let Some(trouble) = trouble {
        return Err(trouble);
    }
    let none = |what: &str| Trouble::Transport(what.to_owned());
    let result = result.ok_or_else(|| none("the program gave no result"))?;
    let (version, shape) = first.ok_or_else(|| none("the program gave no first event"))?;
    if result["is_error"] != false || result["subtype"] != "success" {
        return Err(none("the program reports an error"));
    }
    let used: Vec<&String> = result["modelUsage"]
        .as_object()
        .map_or_else(Vec::new, |models| models.keys().collect());
    if used != [model] {
        return Err(Trouble::Refused("another model answered".into()));
    }
    if result["num_turns"] != 1 {
        return Err(Trouble::Refused("more than one turn".into()));
    }
    let usage = |name: &str| result["usage"][name].as_u64().unwrap_or(0);
    let tokens = usage("input_tokens")
        + usage("cache_creation_input_tokens")
        + usage("cache_read_input_tokens");
    let Some(reply) = result["result"].as_str() else {
        return Err(Trouble::Refused("the result has no text".into()));
    };
    Ok(Heard {
        version,
        shape,
        tokens,
        reply: reply.to_owned(),
    })
}

/// Whether a call was given what the freeze says and no more.
///
/// # Errors
/// [`Trouble::Breach`].
pub fn is_as_frozen(heard: &Heard, request: &Request, context: &Context) -> Result<(), Trouble> {
    if heard.version != context.version {
        return breach("the program has another version than the frozen one");
    }
    if heard.shape != context.shape {
        return breach("the first event has another shape than the frozen one");
    }
    // No text of words takes so many tokens.
    let most = context.tokens
        + (request.prompt.len() + request.item.len()) as u64 / BYTES_PER_TOKEN as u64;
    if heard.tokens > most {
        return breach("the input is larger than the request explains");
    }
    Ok(())
}

/// A made-up question that asks a model what else it was given. It names nothing of
/// any project.
#[must_use]
pub fn probe_request() -> Request {
    Request {
        prompt: "You answer questions about what you were given.".to_owned(),
        item: "This is a test on a made-up question. List, one per line, everything you were \
               given besides this message: every other instruction, block, reminder, note, \
               tool, file or piece of data, with its heading if it has one and a few words on \
               what it holds. If there are notes on any project, say so. Do not repeat a name, \
               an e-mail address or another personal detail: write that there is one."
            .to_owned(),
    }
}

/// What came of a call, before it is judged.
#[derive(Debug)]
struct Printed {
    /// All that the program printed, or why there is nothing.
    stream: Result<String, Trouble>,
    /// What was wrong with the folder after the call, if anything was.
    changed: Option<String>,
}

/// What a call is worth that ran in a folder which was changed meanwhile: a good answer
/// does not count. A breach stays a breach, a limit a limit, and no answer no answer.
fn unless_changed(heard: Result<Heard, Trouble>, changed: Option<&str>) -> Result<Heard, Trouble> {
    match (heard, changed) {
        (Ok(_), Some(why)) => Err(Trouble::Refused(why.to_owned())),
        (heard, _) => heard,
    }
}

/// How the program is started.
#[derive(Debug, Clone)]
pub struct Program {
    /// Its path or name.
    pub path: PathBuf,
    /// Whether the flags and variables that clear the context are left out. Only the
    /// test that a breach is seen does that.
    pub plain: bool,
}

impl Program {
    /// See that `folder` is a folder of this user alone, empty and in no project.
    fn check(folder: &Path) -> Result<(), Error> {
        let io = |e| Error::Io(folder.to_path_buf(), e);
        let user = own::user().map_err(io)?;
        own::check(folder, user).map_err(io)?;
        own::check_parent(folder, user).map_err(io)?;
        if std::fs::read_dir(folder).map_err(io)?.next().is_some() {
            return Err(Error::Refused("the folder of the calls is not empty"));
        }
        let project = |d: &Path| {
            [".git", ".claude", "CLAUDE.md", "AGENTS.md"]
                .iter()
                .any(|name| d.join(name).exists())
        };
        if folder.ancestors().any(project) {
            return Err(Error::Refused("the folder of the calls is in a project"));
        }
        Ok(())
    }

    /// [`Self::check`], and if that fails once more after `wait`. All calls that run at a
    /// time share the folder, and a file that the program of one has there for a moment
    /// must neither end the run nor cost another call its honest answer.
    fn check_twice(folder: &Path, wait: impl FnOnce()) -> Result<(), Error> {
        Self::check(folder).or_else(|_| {
            wait();
            Self::check(folder)
        })
    }

    /// Make one call in `folder`, made if it is missing. Nothing is asked unless it is as
    /// it must be. How it is after the call is told beside what was printed, which has to
    /// be judged first: see [`unless_changed`].
    ///
    /// The folder is checked and then entered by its path. That is safe only because
    /// [`Self::check`] also sees that nobody else can replace it.
    fn call_in(&self, folder: &Path, model: &str, request: &Request) -> Result<Printed, Error> {
        let wait = || std::thread::sleep(SHORT_WAIT);
        own::make(folder).map_err(|e| Error::Io(folder.to_path_buf(), e))?;
        Self::check_twice(folder, wait)?;
        let stream = self.ask(folder, model, request)?;
        let changed = Self::check_twice(folder, wait).err();
        Ok(Printed {
            stream,
            changed: changed.map(|e| format!("after the call, {e}")),
        })
    }

    /// Start the program in `folder` and return all that it printed.
    fn ask(
        &self,
        folder: &Path,
        model: &str,
        request: &Request,
    ) -> Result<Result<String, Trouble>, Error> {
        let mut command = Command::new(&self.path);
        command
            .current_dir(folder)
            .args(["-p", "--model", model])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if self.plain {
            command.args(["--no-session-persistence", "--output-format", "stream-json"]);
            command.args(["--verbose", "--include-hook-events"]);
        } else {
            command
                .args(FLAGS)
                .arg(&request.prompt)
                .env_clear()
                .envs(SET);
            for name in PASSED_ON {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
        }
        let failed = |e: std::io::Error| Error::Model(format!("it cannot be started: {e}"));
        let mut child = command.spawn().map_err(failed)?;
        let mut stdout = child.stdout.take().expect("piped");
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        });
        // If the program ends without reading it all, its output says so.
        let _ = child
            .stdin
            .take()
            .expect("piped")
            .write_all(request.item.as_bytes());
        let began = Instant::now();
        let in_time = loop {
            match child.try_wait().map_err(failed)? {
                Some(_) => break true,
                None if began.elapsed() > TIMEOUT => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        if !in_time {
            // A process it started may hold the pipe open: do not wait for the rest.
            return Ok(Err(Trouble::Transport("it took too long".into())));
        }
        Ok(Ok(reader.join().unwrap_or_default()))
    }

    /// Before any item is sent: ask the made-up question of [`probe_request`] once and
    /// see that the call is as frozen. A program that was updated or set up otherwise is
    /// thus found while nothing of the screen has been asked. Returns why the run cannot
    /// begin for now, if it cannot.
    fn try_out(&self, room: &Path, context: &Context) -> Result<Option<String>, Error> {
        let (request, model) = (probe_request(), Model::Sonnet.id());
        let Printed { stream, changed } = self.call_in(room, model, &request)?;
        let heard = stream
            .and_then(|stream| read_stream(&stream, model))
            .and_then(|heard| is_as_frozen(&heard, &request, context).map(|()| heard));
        match unless_changed(heard, changed.as_deref()) {
            Ok(_) => Ok(None),
            Err(trouble @ Trouble::Breach(_)) => Err(Error::Model(format!(
                "nothing was asked, because a made-up question was not given the frozen context: {}",
                trouble.text()
            ))),
            Err(trouble) => Ok(Some(trouble.text())),
        }
    }

    /// Ask each model the made-up question of [`probe_request`], and return the
    /// context to freeze with the replies.
    ///
    /// # Errors
    /// [`Error::Model`] if a call fails or a model was given a tool, note or hook.
    pub fn probe(&self) -> Result<(Context, Vec<(Model, String)>), Error> {
        let request = probe_request();
        let mut all: Vec<(Model, Heard)> = Vec::new();
        for model in Model::ALL {
            let Printed { stream, changed } =
                self.call_in(Path::new(FOLDER), model.id(), &request)?;
            let heard = stream.and_then(|stream| read_stream(&stream, model.id()));
            let heard = unless_changed(heard, changed.as_deref())
                .map_err(|trouble| Error::Model(trouble.text()))?;
            all.push((model, heard));
        }
        let (one, other) = (&all[0].1, &all[1].1);
        if (&one.version, &one.shape) != (&other.version, &other.shape) {
            return Err(Error::Model(
                "the models were given different contexts".into(),
            ));
        }
        let tokens = one.tokens.max(other.tokens);
        let context = Context::new(&one.version, &one.shape, tokens);
        let replies = all.into_iter().map(|(m, heard)| (m, heard.reply));
        Ok((context, replies.collect()))
    }
}

/// A line of the private log of calls.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Logged {
    /// SHA-256 of the request file.
    pub request: String,
    /// The model asked.
    pub model: String,
    /// The name of its files.
    pub name: String,
    /// When it began, UTC.
    pub time: String,
    /// How long it took.
    pub seconds: u64,
    /// Which try it was, from 1.
    pub attempt: u32,
    /// "answered", or why not.
    pub outcome: String,
    /// SHA-256 of the answer file, if this try led to one.
    pub answer: Option<String>,
}

/// The log of the calls in a folder.
#[must_use]
pub fn log_file(folder: &Path) -> PathBuf {
    folder.join("model-screen-calls.jsonl")
}

/// Read the log of the calls; empty if there is none.
///
/// # Errors
/// [`Error::Io`] or [`Error::Input`].
pub fn read_log(folder: &Path) -> Result<Vec<Logged>, Error> {
    let path = log_file(folder);
    if !path.exists() {
        return Ok(Vec::new());
    }
    read(&path)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()
        .map_err(|_| Error::Input("a line of the log of calls cannot be read"))
}

/// Whether a call of this log was given more than its request. Then the screen can only
/// be given up.
#[must_use]
pub fn is_breached(log: &[Logged]) -> bool {
    log.iter().any(|line| line.outcome.starts_with(BREACH))
}

/// Write again each answer that the log has and the folder has not, as after a crash
/// between the two, from what the program printed then.
fn restore(folder: &Path, log: &[Logged]) -> Result<(), Error> {
    for line in log {
        let Some(wanted) = &line.answer else { continue };
        let model = Model::ALL.into_iter().find(|m| m.id() == line.model);
        let model = model.ok_or(Error::Input("the log of calls names another model"))?;
        let path = file(folder, "answers", model, &line.name);
        if path.exists() {
            continue;
        }
        let reply = if line.outcome == ANSWERED {
            let stream = read(&stream_file(folder, model, &line.name, line.attempt))?;
            read_stream(&stream, model.id())
                .ok()
                .map(|heard| heard.reply)
        } else {
            None
        };
        let answer = Answer {
            request: line.request.clone(),
            model: line.model.clone(),
            reply,
        };
        let answer = answer.to_json();
        if digest(&answer) != *wanted {
            return Err(Error::Input("a lost answer cannot be written again"));
        }
        write(&path, &answer)?;
    }
    Ok(())
}

/// Where the output of one try is kept.
fn stream_file(folder: &Path, model: Model, name: &str, attempt: u32) -> PathBuf {
    folder
        .join("streams")
        .join(model.id())
        .join(format!("{name}-{attempt}.jsonl"))
}

/// The outcome of a call that brought a reply.
const ANSWERED: &str = "answered";

/// How a run of calls ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ran {
    /// Calls answered.
    pub answered: usize,
    /// Calls that failed for good.
    pub failed: usize,
    /// Calls without an answer file, still to be made.
    pub left: usize,
    /// Why the run stopped before the end.
    pub stopped: Option<String>,
}

/// A call without any answer after its last try, before it is known whether the
/// program or the provider was out of order altogether.
struct Unheard {
    line: Logged,
    model: Model,
    answer: String,
}

struct State {
    /// None once the run has stopped: what gets no answer after that stays open.
    unheard: Vec<Unheard>,
    waiting: VecDeque<(Model, String)>,
    ran: Ran,
    in_a_row: u32,
    error: Option<Error>,
}

/// Make every call in `folder` that has no answer file yet, `jobs` at a time.
///
/// # Errors
/// [`Error::Refused`] if the folder's frozen context is not of this program, or
/// [`Error::Io`], also if others than this user may look into the folder.
pub fn run(folder: &Path, program: &Program, jobs: usize) -> Result<Ran, Error> {
    run_in(Path::new(FOLDER), folder, program, jobs)
}

/// [`run`], with the program started in `room`.
fn run_in(room: &Path, folder: &Path, program: &Program, jobs: usize) -> Result<Ran, Error> {
    is_private(folder)?;
    let context: Context = parsed(&folder.join("context.json"))?;
    if !context.is_of_this_program() {
        return Err(Error::Refused("the frozen context is not of this program"));
    }
    let log = read_log(folder)?;
    if is_breached(&log) {
        return Err(Error::Refused(
            "a call was given more than its request: the screen can only be given up",
        ));
    }
    restore(folder, &log)?;
    let mut waiting = VecDeque::new();
    for model in Model::ALL {
        let dir = folder.join("requests").join(model.id());
        let entries = std::fs::read_dir(&dir).map_err(|e| Error::Io(dir.clone(), e))?;
        let mut names: Vec<String> = entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                Some(path.file_stem()?.to_str()?.to_owned())
            })
            .collect();
        names.sort();
        waiting.extend(names.into_iter().map(|name| (model, name)));
    }
    waiting.retain(|(model, name)| !file(folder, "answers", *model, name).exists());
    if waiting.is_empty() {
        return Ok(Ran::default());
    }
    if let Some(why) = program.try_out(room, &context)? {
        return Ok(Ran {
            left: waiting.len(),
            stopped: Some(why),
            ..Ran::default()
        });
    }
    let state = Mutex::new(State {
        unheard: Vec::new(),
        ran: Ran {
            left: waiting.len(),
            ..Ran::default()
        },
        waiting,
        in_a_row: 0,
        error: None,
    });
    std::thread::scope(|scope| {
        for _ in 0..jobs.max(1) {
            scope.spawn(|| loop {
                let next = {
                    let mut state = state.lock().expect("no panic");
                    if state.ran.stopped.is_some() || state.error.is_some() {
                        return;
                    }
                    state.waiting.pop_front()
                };
                let Some((model, name)) = next else { return };
                let done = one_call(room, folder, program, &context, model, &name, &state);
                if let Err(e) = done {
                    state.lock().expect("no panic").error = Some(e);
                }
            });
        }
    });
    let mut state = state.into_inner().expect("no panic");
    state.settle(folder)?;
    state.error.map_or(Ok(state.ran), Err)
}

impl State {
    /// Nothing worked any more, and no answer was seen: these calls stay open.
    fn leave_open(&mut self, folder: &Path) -> Result<(), Error> {
        for Unheard { mut line, .. } in std::mem::take(&mut self.unheard) {
            line.answer = None;
            append(&log_file(folder), &line)?;
        }
        Ok(())
    }

    /// The calls without an answer are failed for good: others were answered since, or
    /// the run ended for another reason.
    fn settle(&mut self, folder: &Path) -> Result<(), Error> {
        for Unheard {
            line,
            model,
            answer,
        } in std::mem::take(&mut self.unheard)
        {
            append(&log_file(folder), &line)?;
            write(&file(folder, "answers", model, &line.name), &answer)?;
            self.ran.failed += 1;
            self.ran.left -= 1;
        }
        Ok(())
    }
}

/// Make one call, with its tries, and keep what came of it.
fn one_call(
    room: &Path,
    folder: &Path,
    program: &Program,
    context: &Context,
    model: Model,
    name: &str,
    state: &Mutex<State>,
) -> Result<(), Error> {
    let text = read(&file(folder, "requests", model, name))?;
    let request: Request =
        serde_json::from_str(&text).map_err(|_| Error::Input("a request cannot be read"))?;
    for attempt in 1..=TRIES {
        let (time, began) = (crate::run::now(), Instant::now());
        let Printed { stream, changed } = program.call_in(room, model.id(), &request)?;
        let heard = stream.and_then(|stream| {
            // Kept beside the log: it may hold whatever the program prints.
            let path = stream_file(folder, model, name, attempt);
            let kept = write(&path, &stream);
            let heard = read_stream(&stream, model.id()).and_then(|heard| {
                is_as_frozen(&heard, &request, context)?;
                Ok(heard)
            });
            kept.map_err(|_| Trouble::Transport("its output cannot be kept".into()))?;
            heard
        });
        let heard = unless_changed(heard, changed.as_deref());
        let again = matches!(&heard, Err(Trouble::Transport(_))) && attempt < TRIES;
        let answer = match &heard {
            Ok(heard) => Some(Some(heard.reply.clone())),
            Err(Trouble::Limit) => None,
            Err(_) if again => None,
            Err(_) => Some(None),
        };
        let answer = answer.map(|reply| {
            let answer = Answer {
                request: digest(&text),
                model: model.id().to_owned(),
                reply,
            };
            answer.to_json()
        });
        let line = Logged {
            request: digest(&text),
            model: model.id().to_owned(),
            name: name.to_owned(),
            time,
            seconds: began.elapsed().as_secs(),
            attempt,
            outcome: match &heard {
                Ok(_) => ANSWERED.to_owned(),
                Err(trouble) => match changed {
                    Some(why) if *trouble != Trouble::Refused(why.clone()) => {
                        format!("{}; {why}", trouble.text())
                    }
                    _ => trouble.text(),
                },
            },
            answer: answer.as_deref().map(digest),
        };
        let mut state = state.lock().expect("no panic");
        if let (Err(Trouble::Transport(_)), Some(answer)) = (&heard, &answer) {
            state.unheard.push(Unheard {
                line,
                model,
                answer: answer.clone(),
            });
            state.in_a_row += 1;
            if state.ran.stopped.is_some() {
                return state.leave_open(folder);
            }
        } else {
            append(&log_file(folder), &line)?;
            if let Some(answer) = &answer {
                write(&file(folder, "answers", model, name), answer)?;
                state.ran.left -= 1;
            }
            match &heard {
                Ok(_) => {
                    state.ran.answered += 1;
                    state.in_a_row = 0;
                    return state.settle(folder);
                }
                Err(_) if again => {}
                Err(_) if answer.is_some() => {
                    state.ran.failed += 1;
                    state.in_a_row += 1;
                }
                Err(_) => {}
            }
        }
        if let (Err(trouble), false) = (heard, again) {
            if matches!(trouble, Trouble::Limit | Trouble::Breach(_)) {
                // What had used up its tries before this has failed.
                state.settle(folder)?;
            } else if state.in_a_row >= MOST_FAILURES {
                state.leave_open(folder)?;
            } else {
                return Ok(());
            }
            state.ran.stopped.get_or_insert(trouble.text());
            return Ok(());
        }
        drop(state);
        std::thread::sleep(Duration::from_secs(u64::from(attempt) * 2));
    }
    Ok(())
}

fn append(path: &Path, line: &Logged) -> Result<(), Error> {
    let io = |e| Error::Io(path.to_path_buf(), e);
    let mut file = own::file().append(true).open(path).map_err(io)?;
    let text = serde_json::to_string(line).expect("plain data");
    writeln!(file, "{text}").map_err(io)
}

/// Write the context that a probe found.
///
/// # Errors
/// [`Error::Io`].
pub fn write_context(path: &Path, context: &Context) -> Result<(), Error> {
    write(path, &pretty(context))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MODEL: &str = "claude-opus-5-6";

    fn first() -> Value {
        json!({"type":"system","subtype":"init","tools":[],"mcp_servers":[],"skills":[],
            "slash_commands":[],"additional_directories":[],"claude_code_version":"9.9",
            "agents":["one"],"plugins":[],"output_style":"default",
            "permissionMode":"default","apiKeySource":"none"})
    }

    fn assistant(kind: &str) -> Value {
        json!({"type":"assistant","message":{"model":MODEL,"content":[{"type":kind}]}})
    }

    fn result() -> Value {
        json!({"type":"result","subtype":"success","is_error":false,"num_turns":1,
            "result":"no","modelUsage":{MODEL:{}},
            "usage":{"input_tokens":2,"cache_creation_input_tokens":600}})
    }

    fn stream(events: &[Value]) -> Result<Heard, Trouble> {
        let text: Vec<String> = events.iter().map(Value::to_string).collect();
        read_stream(&text.join("\n"), MODEL)
    }

    #[test]
    fn a_clean_call_is_heard() {
        let heard = stream(&[first(), assistant("thinking"), assistant("text"), result()]);
        let heard = heard.unwrap();
        assert_eq!((heard.tokens, heard.reply.as_str()), (602, "no"));
        assert_eq!(heard.version, "9.9");
    }

    #[test]
    fn whatever_a_model_is_given_besides_is_a_breach() {
        let is_breach = |events: &[Value]| matches!(stream(events), Err(Trouble::Breach(_)));
        for name in EMPTY {
            let mut event = first();
            event[name] = json!(["something"]);
            assert!(is_breach(&[event, result()]), "{name}");
            let mut event = first();
            event.as_object_mut().unwrap().remove(name);
            assert!(is_breach(&[event, result()]), "{name} not said");
        }
        for name in ABSENT {
            let mut event = first();
            event[name] = json!({"auto": "/a/folder"});
            assert!(is_breach(&[event, result()]), "{name}");
        }
        for sort in ["hook_started", "hook_response", "informational"] {
            let event = json!({"type":"system","subtype":sort});
            assert!(is_breach(&[event, first(), result()]), "{sort}");
        }
        let mut counter = json!({"type":"system","subtype":"thinking_tokens",
            "estimated_tokens":50});
        assert!(!is_breach(&[first(), counter.clone(), result()]));
        counter["note"] = json!("a note");
        assert!(is_breach(&[first(), counter, result()]));
        assert!(is_breach(&[first(), assistant("tool_use"), result()]));
        assert!(is_breach(&[first(), json!({"type":"user"}), result()]));
        assert!(is_breach(&[first(), first(), result()]));
    }

    #[test]
    fn a_context_that_differs_from_the_frozen_one_is_a_breach() {
        let heard = stream(&[first(), result()]).unwrap();
        let request = probe_request();
        let context = Context::new("9.9", &heard.shape, 600);
        assert!(context.is_of_this_program());
        assert_eq!(is_as_frozen(&heard, &request, &context), Ok(()));
        let other = Context::new("9.8", &heard.shape, 600);
        assert!(is_as_frozen(&heard, &request, &other).is_err());
        let mut agents = first();
        agents["agents"] = json!(["one", "two"]);
        let more = stream(&[agents, result()]).unwrap();
        assert!(is_as_frozen(&more, &request, &context).is_err());
        let long = Heard {
            tokens: 5_000,
            ..heard
        };
        assert!(is_as_frozen(&long, &request, &context).is_err());
        // Every setting is frozen, the limits among them.
        let limits = [context.timeout_seconds, u64::from(context.tries)];
        assert_eq!(limits, [TIMEOUT.as_secs(), u64::from(TRIES)]);
        for change in [
            (|c: &mut Context| drop(c.flags.pop())) as fn(&mut Context),
            |c| c.timeout_seconds = 5,
            |c| c.tries = 9,
            |c| c.most_failures = 50,
            |c| c.bytes_per_token = 1,
        ] {
            let mut other = context.clone();
            change(&mut other);
            assert!(!other.is_of_this_program());
        }
    }

    /// The folder that the calls share could be made or filled by somebody else.
    #[test]
    fn a_call_needs_an_empty_folder_of_this_user_before_and_after() {
        use std::fs::{create_dir, set_permissions, Permissions};
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let program = |body: &str| {
            let path = at("stand-in");
            let script = format!("#!/bin/sh\ncat > /dev/null\necho x >> ../asked\n{body}\n");
            std::fs::write(&path, script).unwrap();
            set_permissions(&path, Permissions::from_mode(0o700)).unwrap();
            Program { path, plain: false }
        };
        let asked = || std::fs::read_to_string(at("asked")).map_or(0, |text| text.lines().count());
        let call = |program: &Program, name| program.call_in(&at(name), MODEL, &probe_request());

        // Made if it is missing, and used again.
        let clean = program("echo printed");
        for times in 1..=2 {
            let said = call(&clean, "good").unwrap();
            assert_eq!(said.stream, Ok("printed\n".to_owned()));
            assert_eq!(said.changed, None);
            assert_eq!(asked(), times);
        }
        let mode = std::fs::metadata(at("good")).unwrap().permissions().mode();
        assert_eq!(mode & 0o7777, 0o700);

        // Nothing is asked in a folder that is not as it must be.
        create_dir(at("open")).unwrap();
        set_permissions(at("open"), Permissions::from_mode(0o755)).unwrap();
        symlink(at("good"), at("link")).unwrap();
        own::make(&at("full")).unwrap();
        std::fs::write(at("full/note"), "").unwrap();
        for (name, why) in [("open", "mode"), ("link", "link"), ("full", "not empty")] {
            let error = call(&clean, name).unwrap_err().to_string();
            assert!(error.contains(why), "{error}");
        }
        // Nor in one that others could replace between the check and the call.
        set_permissions(dir.path(), Permissions::from_mode(0o777)).unwrap();
        let error = call(&clean, "good").unwrap_err().to_string();
        assert!(error.contains("replace"), "{error}");
        set_permissions(dir.path(), Permissions::from_mode(0o700)).unwrap();
        assert_eq!(asked(), 2);

        // It is seen if the folder was changed meanwhile.
        for (name, body) in [
            ("left", "echo x > note"),
            ("opened", "chmod 755 ."),
            ("swapped", "mv ../swapped ../away; ln -s away ../swapped"),
        ] {
            let said = call(&program(body), name).unwrap();
            assert!(said.changed.is_some(), "{name}: {said:?}");
            assert!(call(&clean, name).is_err(), "{name}");
        }
    }

    #[test]
    fn a_file_that_is_gone_after_a_moment_costs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (room, note) = (dir.path().join("room"), dir.path().join("room/note"));
        own::make(&room).unwrap();
        std::fs::write(&note, "").unwrap();
        assert!(Program::check_twice(&room, || ()).is_err());
        Program::check_twice(&room, || std::fs::remove_file(&note).unwrap()).unwrap();
        Program::check_twice(&room, || panic!("a good folder is not waited for")).unwrap();
    }

    /// What a program that leaves a file in the folder says is kept and judged like any
    /// other. Only a good answer is lost by the file.
    #[test]
    fn a_changed_folder_hides_no_breach_no_limit_and_no_missing_answer() {
        use std::os::unix::fs::PermissionsExt;
        let limit = json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}});
        let good = [first(), result()].map(|e| e.to_string()).join("\n");
        let context = {
            let heard = read_stream(&good, MODEL).unwrap();
            Context::new(&heard.version, &heard.shape, heard.tokens)
        };
        for (events, outcome, answered) in [
            (vec![first(), assistant("tool_use"), result()], BREACH, true),
            (vec![first(), limit, result()], "stopped: ", false),
            (vec![first()], "no answer: ", false),
            (vec![first(), result()], "refused: ", true),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let [room, calls, path] = ["room", "calls", "stand-in"].map(|n| dir.path().join(n));
            let printed = events.iter().map(|e| format!("{e}\n")).collect::<String>();
            // The made-up question before the first call is answered well, by either model.
            let script = format!(
                "#!/bin/sh\nif [ \"$(cat)\" = item ]; then echo x > note; cat <<'END'\n\
                 {printed}END\nelse sed \"s/{MODEL}/$3/\" <<'END'\n{good}\nEND\nfi\n"
            );
            std::fs::write(&path, script).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
            write_context(&calls.join("context.json"), &context).unwrap();
            let request = Request {
                prompt: "prompt".into(),
                item: "item".into(),
            };
            write(
                &file(&calls, "requests", Model::Opus, "0001"),
                &request.to_json(),
            )
            .unwrap();
            own::make_all(&calls.join("requests").join(Model::Sonnet.id())).unwrap();

            let ran = run_in(&room, &calls, &Program { path, plain: false }, 1);
            let log = read_log(&calls).unwrap();
            assert_eq!(log.len(), 1, "{outcome}: {log:?}");
            let said = &log[0].outcome;
            assert!(said.starts_with(outcome), "{outcome}: {said}");
            assert_eq!(said.matches("after the call, ").count(), 1, "{said}");
            assert!(said.contains("not empty"), "{said}");
            assert_eq!(is_breached(&log), outcome == BREACH);
            let kept = read(&stream_file(&calls, Model::Opus, "0001", 1)).unwrap();
            assert_eq!(kept, printed);
            let answer = file(&calls, "answers", Model::Opus, "0001");
            assert_eq!(answer.exists(), answered, "{outcome}");
            assert_eq!(log[0].answer.is_some(), answered, "{outcome}");
            if outcome == "no answer: " {
                // It is tried again, and not in that folder: the call stays open.
                assert!(ran.unwrap_err().to_string().contains("not empty"));
            } else {
                let ran = ran.unwrap();
                assert_eq!((ran.answered, ran.failed), (0, usize::from(answered)));
                assert_eq!(ran.stopped.is_some(), outcome != "refused: ");
            }
        }
    }

    #[test]
    fn a_failure_is_told_from_an_answer_that_does_not_count() {
        let with = |name: &str, value: Value| {
            let mut event = result();
            event[name] = value;
            stream(&[first(), event])
        };
        let refused = |r| matches!(r, Err(Trouble::Refused(_)));
        assert!(refused(with("modelUsage", json!({"claude-sonnet-5": {}}))));
        assert!(refused(with("modelUsage", json!({MODEL: {}, "x": {}}))));
        assert!(refused(with("num_turns", json!(2))));
        let failed = |r| matches!(r, Err(Trouble::Transport(_)));
        assert!(failed(with("is_error", json!(true))));
        assert!(failed(stream(&[first()])));
        assert_eq!(with("api_error_status", json!(429)), Err(Trouble::Limit));
        let limit = json!({"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}});
        assert_eq!(stream(&[first(), limit, result()]), Err(Trouble::Limit));
    }
}
