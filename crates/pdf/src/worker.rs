//! Pdfium jobs: local for crate tests, and one killable child process per server job.

use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use gs_base::re::{self, Re};
use gs_base::regexp::new_regexp;
use gs_json::{Json, json, parse, stringify};
use pdfium_render::prelude::Pdfium;
use tokio::sync::oneshot;

use crate::open::MAX_PDF_PAGES;
use crate::render::MAX_ENCODED_BYTES;
use crate::text::MAX_PAGE_TEXT_UNITS;
use crate::{info, ops, piece, render, text, wire};

const STOPPED: &str = "The PDF reader stopped";
const TIMED_OUT: &str = "The PDF took too long to read.";
const INVALID_REQUEST: &str = "The PDF reader received an invalid request";
const WORKER_ARG: &str = "--pdf-worker";
const WORKER_TIMEOUT: Duration = Duration::from_secs(30);
const POLL_INTERVAL: Duration = Duration::from_millis(10);
const MAX_JSON_BYTES: usize = 64 * 1024 * 1024;
const MAX_MATCH_REQUESTS: usize = 5;
pub const BUSY: &str = "The PDF reader is busy.";

type LocalJob = Box<dyn FnOnce(Result<&Pdfium, String>) + Send>;
pub(crate) type Matcher = Box<dyn FnMut(&str, &str) -> Option<(usize, usize)> + Send>;

enum Job {
	Local { library: PathBuf, run: LocalJob },
	Process(ProcessJob),
}

struct ProcessJob {
	executable: Arc<Path>,
	library: Arc<Path>,
	file: PathBuf,
	request: Json,
	matcher: Option<Matcher>,
	reply: oneshot::Sender<Result<wire::Output, String>>,
}

/// The server opts in before it constructs `App`; other crate users keep the direct test backend.
static ISOLATE: AtomicBool = AtomicBool::new(false);

/// Makes every subsequently constructed `Pdf::from_env` use the current executable as its worker.
pub fn enable_isolation() {
	ISOLATE.store(true, Ordering::SeqCst);
}

/// The handle to the PDF runner (cheap to clone).
#[derive(Clone)]
pub struct Pdf {
	library: Arc<Path>,
	executable: Option<Result<Arc<Path>, String>>,
}

impl Pdf {
	/// Loads nothing until the first local test job; `resources` holds Pdfium's library.
	pub fn new(resources: &Path) -> Pdf {
		Pdf { library: Pdfium::pdfium_platform_library_name_at_path(resources).into(), executable: None }
	}

	/// The library file `LH_PDFIUM_PATH` names wins when it is set. The server uses a fresh child
	/// process for each job after `enable_isolation`; direct crate users retain the local backend.
	pub fn from_env(resources: &Path) -> Pdf {
		let mut pdf = Pdf::choose(std::env::var_os("LH_PDFIUM_PATH"), resources);
		if ISOLATE.load(Ordering::SeqCst) {
			pdf.executable = Some(std::env::current_exe().map(|file| Arc::<Path>::from(file)).map_err(|error| format!("The PDF reader could not start: {error}")));
		}
		pdf
	}

	fn choose(named: Option<OsString>, resources: &Path) -> Pdf {
		named.map_or_else(|| Pdf::new(resources), |file| Pdf { library: PathBuf::from(file).into(), executable: None })
	}

	pub(crate) fn is_isolated(&self) -> bool {
		self.executable.is_some()
	}

	/// Runs trusted crate-test work on the process-lifetime Pdfium thread.
	pub(crate) async fn run_local<T: Send + 'static>(
		&self,
		work: impl FnOnce(&Pdfium) -> Result<T, String> + Send + 'static,
	) -> Result<T, String> {
		let (reply, answer) = oneshot::channel();
		let run: LocalJob = Box::new(move |library| {
			let _ = reply.send(library.and_then(work));
		});
		enqueue(Job::Local { library: self.library.to_path_buf(), run })?;
		answer.await.unwrap_or_else(|_| Err(STOPPED.to_owned()))
	}

	/// Runs one typed operation in a child process and waits for its bounded response.
	pub(crate) async fn run_isolated(&self, file: &Path, request: Json, matcher: Option<Matcher>) -> Result<wire::Output, String> {
		let executable = match self.executable.as_ref() {
			Some(Ok(executable)) => executable.clone(),
			Some(Err(error)) => return Err(error.clone()),
			None => return Err(STOPPED.to_owned()),
		};
		let (reply, answer) = oneshot::channel();
		enqueue(Job::Process(ProcessJob {
			executable,
			library: self.library.clone(),
			file: file.to_owned(),
			request,
			matcher,
			reply,
		}))?;
		answer.await.unwrap_or_else(|_| Err(STOPPED.to_owned()))
	}
}

fn enqueue(job: Job) -> Result<(), String> {
	jobs()?.try_send(job).map_err(|error| match error {
		TrySendError::Full(_) => BUSY.to_owned(),
		TrySendError::Disconnected(_) => STOPPED.to_owned(),
	})
}

/// The bounded queue into the one local runner or child-process supervisor, started on first use.
fn jobs() -> Result<&'static SyncSender<Job>, String> {
	static JOBS: OnceLock<Result<SyncSender<Job>, String>> = OnceLock::new();
	JOBS.get_or_init(|| {
		let (sender, jobs) = mpsc::sync_channel(4);
		std::thread::Builder::new()
			.name("pdfium".into())
			.spawn(move || serve(jobs))
			.map(|_| sender)
			.map_err(|error| format!("The PDF reader could not start: {error}"))
	})
	.as_ref()
	.map_err(Clone::clone)
}

/// Runs jobs in order. A local panic or a stopped worker loses only its own answer.
fn serve(jobs: Receiver<Job>) {
	let mut library: Option<Pdfium> = None;
	for job in jobs {
		match job {
			Job::Local { library: file, run } => {
				let ready = library.take().map_or_else(|| load(&file), Ok);
				let _ = catch_unwind(AssertUnwindSafe(|| run(ready.as_ref().map_err(Clone::clone))));
				library = ready.ok();
			}
			Job::Process(ProcessJob { executable, library, file, request, matcher, reply }) => {
				if reply.is_closed() {
					continue;
				}
				let result = catch_unwind(AssertUnwindSafe(|| run_process(executable, library, file, request, matcher, || reply.is_closed())))
					.unwrap_or_else(|_| Err(STOPPED.to_owned()));
				let _ = reply.send(result);
			}
		}
	}
}

fn run_process(executable: Arc<Path>, library: Arc<Path>, file: PathBuf, request: Json, matcher: Option<Matcher>, canceled: impl Fn() -> bool) -> Result<wire::Output, String> {
	let mut command = Command::new(executable.as_ref());
	command
		.arg(WORKER_ARG)
		.arg(library.as_ref())
		.arg(&file)
		.env_clear()
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::null());
	#[cfg(windows)]
	if let Some(root) = std::env::var_os("SystemRoot") {
		command.env("SystemRoot", root);
	}
	gs_base::child_env::hide_window(&mut command);
	let mut child = command.spawn().map_err(|error| format!("The PDF reader could not start: {error}"))?;
	let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
		let _ = child.kill();
		let _ = child.wait();
		return Err(STOPPED.to_owned());
	};
	let exchange = match std::thread::Builder::new()
		.name("pdfium-io".into())
		.spawn(move || exchange(stdin, stdout, request, matcher))
	{
		Ok(exchange) => exchange,
		Err(error) => {
			let _ = child.kill();
			let _ = child.wait();
			return Err(format!("The PDF reader could not start: {error}"));
		}
	};
	let started = Instant::now();
	let status = loop {
		match child.try_wait() {
			Ok(Some(status)) => break status,
			Ok(None) if started.elapsed() < WORKER_TIMEOUT && !canceled() => std::thread::sleep(POLL_INTERVAL),
			state => {
				let _ = child.kill();
				let _ = child.wait();
				let error = if state.is_ok() && !canceled() { TIMED_OUT } else { STOPPED };
				return Err(error.to_owned());
			}
		}
	};
	if !status.success() {
		return Err(STOPPED.to_owned());
	}
	exchange.join().map_err(|_| STOPPED.to_owned())?
}

fn exchange(mut stdin: std::process::ChildStdin, stdout: std::process::ChildStdout, request: Json, mut matcher: Option<Matcher>) -> Result<wire::Output, String> {
	write_json(&mut stdin, &request)?;
	let mut stdout = BufReader::new(stdout);
	let mut remaining_matches = MAX_MATCH_REQUESTS;
	loop {
		let message = read_json(&mut stdout)?;
		if let Some(asked) = message.get("match") {
			remaining_matches = remaining_matches.checked_sub(1).ok_or_else(|| STOPPED.to_owned())?;
			let text = asked["text"].as_str().filter(|text| text.len() <= 3 * MAX_PAGE_TEXT_UNITS).ok_or_else(|| STOPPED.to_owned())?;
			let words = asked["words"].as_str().ok_or_else(|| STOPPED.to_owned())?;
			let found = matcher.as_mut().ok_or_else(|| STOPPED.to_owned())?(text, words);
			let answer = found.map_or(Json::Null, |(start, end)| json!({ "start": start, "end": end }));
			write_json(&mut stdin, &answer)?;
			continue;
		}
		if let Some(result) = message.get("result") {
			let lengths = binary_lengths(&message["binary_lengths"])?;
			let mut binaries = Vec::with_capacity(lengths.len());
			for length in lengths {
				let mut bytes = vec![0; length];
				stdout.read_exact(&mut bytes).map_err(|_| STOPPED.to_owned())?;
				binaries.push(bytes);
			}
			return Ok(wire::Output { value: result.clone(), binaries });
		}
		if let Some(error) = message["error"].as_str() {
			return Err(error.to_owned());
		}
		return Err(STOPPED.to_owned());
	}
}

fn binary_lengths(value: &Json) -> Result<Vec<usize>, String> {
	let lengths = value.as_arr().filter(|lengths| lengths.len() <= MAX_PDF_PAGES as usize).ok_or_else(|| STOPPED.to_owned())?;
	let mut total = 0usize;
	lengths
		.iter()
		.map(|length| {
			let length = length.as_f64().filter(|number| number.fract() == 0.0 && (0.0..=MAX_ENCODED_BYTES as f64).contains(number)).ok_or_else(|| STOPPED.to_owned())? as usize;
			total = total.checked_add(length).filter(|total| *total <= MAX_ENCODED_BYTES).ok_or_else(|| STOPPED.to_owned())?;
			Ok(length)
		})
		.collect()
}

fn write_json(output: &mut impl Write, value: &Json) -> Result<(), String> {
	let message = stringify(value);
	if message.len() > MAX_JSON_BYTES {
		return Err(STOPPED.to_owned());
	}
	output.write_all(message.as_bytes()).and_then(|_| output.write_all(b"\n")).and_then(|_| output.flush()).map_err(|_| STOPPED.to_owned())
}

fn read_json(input: &mut impl BufRead) -> Result<Json, String> {
	let mut line = String::new();
	let read = input.take((MAX_JSON_BYTES + 1) as u64).read_line(&mut line).map_err(|_| STOPPED.to_owned())?;
	if read == 0 || read > MAX_JSON_BYTES || !line.ends_with('\n') {
		return Err(STOPPED.to_owned());
	}
	parse(line.trim_end_matches(['\r', '\n'])).map_err(|_| STOPPED.to_owned())
}

/// Handles `--pdf-worker <library> <file>` before the server initializes any state.
pub fn worker_main() -> Option<ExitCode> {
	let mut args = std::env::args_os();
	let _ = args.next();
	if args.next().as_deref() != Some(std::ffi::OsStr::new(WORKER_ARG)) {
		return None;
	}
	// The parent enforces the deadline too; this backstop also ends an orphaned native call.
	let Ok(_deadline) = std::thread::Builder::new().name("pdfium-deadline".into()).spawn(|| {
		std::thread::sleep(WORKER_TIMEOUT + Duration::from_secs(1));
		std::process::exit(1);
	}) else {
		return Some(ExitCode::FAILURE);
	};
	#[cfg(unix)]
	if limit_worker().is_err() {
		return Some(ExitCode::FAILURE);
	}
	let result = match (args.next(), args.next(), args.next()) {
		(Some(library), Some(file), None) => serve_process(Path::new(&library), Path::new(&file)),
		_ => Err(INVALID_REQUEST.to_owned()),
	};
	#[expect(clippy::disallowed_methods, reason = "this subprocess writes its response to a private pipe")]
	let mut stdout = std::io::stdout().lock();
	let wrote = match result {
		Ok(output) => finish_process(&mut stdout, Ok(output)),
		Err(error) => finish_process(&mut stdout, Err(error)),
	};
	Some(if wrote.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

#[cfg(unix)]
fn limit_worker() -> std::io::Result<()> {
	use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};
	let cap = |resource, maximum| {
		let inherited = getrlimit(resource);
		let maximum = inherited.maximum.map_or(maximum, |limit| limit.min(maximum));
		let current = inherited.current.map_or(maximum, |limit| limit.min(maximum));
		setrlimit(resource, Rlimit { current: Some(current), maximum: Some(maximum) })
	};
	cap(Resource::Core, 0)?;
	cap(Resource::Cpu, WORKER_TIMEOUT.as_secs())?;
	#[cfg(target_os = "linux")]
	cap(Resource::As, 384 * 1024 * 1024)?;
	Ok(())
}

fn serve_process(library: &Path, file: &Path) -> Result<wire::Output, String> {
	let stdin = std::io::stdin();
	#[expect(clippy::disallowed_methods, reason = "this subprocess writes its response to a private pipe")]
	let stdout = std::io::stdout();
	let mut channel = Channel { input: BufReader::new(stdin.lock()), output: stdout.lock(), failure: None };
	let request = read_json(&mut channel.input).map_err(|_| INVALID_REQUEST.to_owned())?;
	let pdfium = load(library)?;
	let result = execute(&pdfium, file, &request, &mut channel);
	channel.failure.map_or(result, Err)
}

struct Channel<R, W> {
	input: R,
	output: W,
	failure: Option<String>,
}

impl<R: BufRead, W: Write> Channel<R, W> {
	fn ask(&mut self, text: &str, words: &str) -> Option<(usize, usize)> {
		if self.failure.is_some() {
			return None;
		}
		let result = write_json(&mut self.output, &json!({ "match": { "text": text, "words": words } }))
			.and_then(|()| read_json(&mut self.input))
			.and_then(|answer| {
				if answer.is_null() {
					return Ok(None);
				}
				let start = wire_index(&answer["start"])?;
				let end = wire_index(&answer["end"])?;
				Ok(Some((start, end)))
			});
		match result {
			Ok(found) => found,
			Err(error) => {
				self.failure = Some(error);
				None
			}
		}
	}
}

fn execute<R: BufRead, W: Write>(pdfium: &Pdfium, file: &Path, request: &Json, channel: &mut Channel<R, W>) -> Result<wire::Output, String> {
	match request["operation"].as_str().ok_or_else(|| INVALID_REQUEST.to_owned())? {
		"probe" => {
			ops::probe(pdfium, file)?;
			Ok(wire::Output::value(Json::Null))
		}
		"shape" => ops::shape(pdfium, file).map(wire::shape_output),
		"page_sizes" => ops::page_sizes(pdfium, file).map(wire::page_sizes_output),
		"search" => {
			let query = request["query"].as_str().ok_or_else(|| INVALID_REQUEST.to_owned())?;
			let literal = request["literal"].as_bool().ok_or_else(|| INVALID_REQUEST.to_owned())?;
			let pattern = if literal { Re::new(&re::escape(query), "i") } else { new_regexp(query, "i").map_err(|message| format!("Invalid regex: {message}"))? };
			let context = wire::decode_number(&request["context"]).ok_or_else(|| INVALID_REQUEST.to_owned())?;
			ops::search(pdfium, file, pattern, context).map(wire::search_hits_output)
		}
		"info" => info::info(pdfium, file).map(wire::info_output),
		"extract" => text::extract(pdfium, file, request["page_spec"].as_str().ok_or_else(|| INVALID_REQUEST.to_owned())?).map(|text| wire::Output::value(Json::from(text))),
		"quote_boxes" => {
			let page = wire_u32(&request["page"])?;
			text::quote_boxes(pdfium, file, page, |text| channel.ask(text, "")).map(wire::quote_boxes_output)
		}
		"render_pages" => {
			let pages = request["pages"].as_arr().ok_or_else(|| INVALID_REQUEST.to_owned())?.iter().map(wire_i64).collect::<Result<Vec<_>, _>>()?;
			let dpi = if request["dpi"].is_null() { None } else { Some(wire::decode_number(&request["dpi"]).ok_or_else(|| INVALID_REQUEST.to_owned())?) };
			render::render_pages(pdfium, file, &pages, dpi).map(wire::rendered_pages_output)
		}
		"render_piece" => {
			let page = wire_u32(&request["page"])?;
			let crop = wire_crop(&request["crop"])?;
			let width = wire_u32(&request["width"])?;
			let ink = wire_ink(&request["ink"])?;
			render::render_piece(pdfium, file, page, crop, width, ink).map(wire::bytes_output)
		}
		"find_piece" => {
			let page = wire_u32(&request["page"])?;
			let starts = request["starts"].as_str().map(str::to_owned).ok_or_else(|| INVALID_REQUEST.to_owned())?;
			let ends = if request["ends"].is_null() { None } else { Some(request["ends"].as_str().map(str::to_owned).ok_or_else(|| INVALID_REQUEST.to_owned())?) };
			piece::find_piece(pdfium, file, page, starts, ends, |text, words| channel.ask(text, words)).map(wire::found_output)
		}
		_ => Err(INVALID_REQUEST.to_owned()),
	}
}

fn finish_process(output: &mut impl Write, result: Result<wire::Output, String>) -> Result<(), String> {
	match result {
		Err(error) => write_json(output, &json!({ "error": error })),
		Ok(result) => {
			let lengths: Vec<Json> = result.binaries.iter().map(|bytes| Json::from(bytes.len())).collect();
			write_json(output, &json!({ "result": result.value, "binary_lengths": lengths }))?;
			for bytes in result.binaries {
				output.write_all(&bytes).map_err(|_| STOPPED.to_owned())?;
			}
			output.flush().map_err(|_| STOPPED.to_owned())
		}
	}
}

fn wire_index(value: &Json) -> Result<usize, String> {
	value.as_f64().filter(|number| number.fract() == 0.0 && (0.0..=usize::MAX as f64).contains(number)).map(|number| number as usize).ok_or_else(|| INVALID_REQUEST.to_owned())
}

fn wire_u32(value: &Json) -> Result<u32, String> {
	value.as_f64().filter(|number| number.fract() == 0.0 && (0.0..=f64::from(u32::MAX)).contains(number)).map(|number| number as u32).ok_or_else(|| INVALID_REQUEST.to_owned())
}

fn wire_i64(value: &Json) -> Result<i64, String> {
	value.as_i64().ok_or_else(|| INVALID_REQUEST.to_owned())
}

fn wire_crop(value: &Json) -> Result<render::PageCrop, String> {
	let sides = value.as_arr().filter(|sides| sides.len() == 4).ok_or_else(|| INVALID_REQUEST.to_owned())?;
	Ok(render::PageCrop {
		left: sides[0].as_f64().ok_or_else(|| INVALID_REQUEST.to_owned())?,
		top: sides[1].as_f64().ok_or_else(|| INVALID_REQUEST.to_owned())?,
		right: sides[2].as_f64().ok_or_else(|| INVALID_REQUEST.to_owned())?,
		bottom: sides[3].as_f64().ok_or_else(|| INVALID_REQUEST.to_owned())?,
	})
}

fn wire_ink(value: &Json) -> Result<Option<[u8; 3]>, String> {
	if value.is_null() {
		return Ok(None);
	}
	let channels = value.as_arr().filter(|channels| channels.len() == 3).ok_or_else(|| INVALID_REQUEST.to_owned())?;
	let channel = |at: usize| channels[at].as_f64().filter(|number| number.fract() == 0.0 && (0.0..=255.0).contains(number)).map(|number| number as u8).ok_or_else(|| INVALID_REQUEST.to_owned());
	Ok(Some([channel(0)?, channel(1)?, channel(2)?]))
}

/// Pdfium binds once in a process; a server worker process handles exactly one job.
fn load(file: &Path) -> Result<Pdfium, String> {
	let bindings = Pdfium::bind_to_library(file).map_err(|error| format!("The PDF reader could not load {}: {error}", file.display()))?;
	Ok(Pdfium::new(bindings))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_named_library_wins_over_the_resources_folder() {
		let resources = Path::new("/app/resources");
		let named = Pdf::choose(Some("/app/Frameworks/pdfium-here".into()), resources);
		assert_eq!(&*named.library, Path::new("/app/Frameworks/pdfium-here"));
		let by_folder = Pdf::choose(None, resources);
		assert_eq!(by_folder.library.parent(), Some(resources));
		assert_eq!(by_folder.library, Pdf::new(resources).library);
	}

	#[test]
	fn binary_response_budget_is_cumulative() {
		assert_eq!(binary_lengths(&json!([MAX_ENCODED_BYTES - 1, 1])), Ok(vec![MAX_ENCODED_BYTES - 1, 1]));
		assert!(binary_lengths(&json!([MAX_ENCODED_BYTES, 1])).is_err());
	}
}
