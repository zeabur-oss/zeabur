//! External tools, run as subprocesses, and waiting on what they report.

use std::ffi::OsStr;
use std::fmt::{self, Write as _};
use std::io::Read as _;
use std::path::Path;
use std::pin::pin;
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use tokio::io::AsyncWriteExt as _;
use tokio::signal::unix::{SignalKind, signal};

/// How often [`wait_for`] asks again.
const POLL: Duration = Duration::from_secs(2);

/// The limit of a command that asks for or changes one thing.
pub(crate) const QUICK: Duration = Duration::from_mins(2);
/// The limit of a command that downloads or installs something.
pub(crate) const INSTALL: Duration = Duration::from_mins(10);
/// The limit of a command that compiles.
pub(crate) const BUILD: Duration = Duration::from_mins(30);
/// The limit of a command that prints context for a failure: a cluster that does not answer must
/// not hold up the rest.
const REPORT: Duration = Duration::from_secs(20);
/// How long a stopped command has to end by itself before it is killed.
const GRACE: Duration = Duration::from_secs(5);

/// The process group of the command that runs.
static RUNNING: Mutex<Option<Pid>> = Mutex::new(None);

fn running() -> MutexGuard<'static, Option<Pid>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sends `signal` to `group` and waits until nothing of it is left, then kills what still runs
/// after [`GRACE`].
async fn stop(group: Pid, signal: Signal) {
    let _gone = kill_process_group(group, signal);
    let ended = async {
        while test_kill_process_group(group).is_ok() {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    if tokio::time::timeout(GRACE, ended).await.is_err() {
        let _gone = kill_process_group(group, Signal::KILL);
    }
}

/// Passes a signal that ends this program on to the command that runs, which is in a process group
/// of its own and so gets neither Ctrl-C nor what `timeout` sends to this program's group.
pub(crate) fn forward_signals() -> Result<(), String> {
    let context = |e: std::io::Error| format!("listening for signals: {e}");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(context)?;
    let (mut hangup, mut interrupt, mut terminate) = {
        let _entered = runtime.enter();
        (
            signal(SignalKind::hangup()).map_err(context)?,
            signal(SignalKind::interrupt()).map_err(context)?,
            signal(SignalKind::terminate()).map_err(context)?,
        )
    };
    #[expect(
        clippy::significant_drop_tightening,
        reason = "held until the exit, so that no other command starts"
    )]
    thread::spawn(move || {
        let received = runtime.block_on(async {
            tokio::select! {
                _ = hangup.recv() => Signal::HUP,
                _ = interrupt.recv() => Signal::INT,
                _ = terminate.recv() => Signal::TERM,
            }
        });
        let group = running();
        if let Some(group) = *group {
            runtime.block_on(stop(group, received));
        }
        #[expect(clippy::exit, reason = "ends as the signal would have ended it")]
        std::process::exit(128 + received.as_raw());
    });
    Ok(())
}

/// A command line, with what to write to its standard input and how long it may run.
#[derive(Debug)]
pub(crate) struct Cmd {
    command: Command,
    input: Option<Vec<u8>>,
    limit: Duration,
}

impl Cmd {
    /// `program`, stopped with an error, and with everything it started, once it has run for
    /// `limit`.
    pub(crate) fn new(program: impl AsRef<OsStr>, limit: Duration) -> Self {
        let mut command = Command::new(program);
        command.stdin(Stdio::null());
        Self {
            command,
            input: None,
            limit,
        }
    }

    pub(crate) fn arg(mut self, arg: impl AsRef<OsStr>) -> Self {
        self.command.arg(arg);
        self
    }

    pub(crate) fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.command.args(args);
        self
    }

    pub(crate) fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Self {
        self.command.env(key, value);
        self
    }

    pub(crate) fn env_remove(mut self, key: impl AsRef<OsStr>) -> Self {
        self.command.env_remove(key);
        self
    }

    pub(crate) fn current_dir(mut self, dir: impl AsRef<Path>) -> Self {
        self.command.current_dir(dir);
        self
    }

    pub(crate) fn input(mut self, input: impl Into<Vec<u8>>) -> Self {
        self.input = Some(input.into());
        self
    }

    /// Runs it with its output on the terminal.
    pub(crate) fn run(self) -> Result<(), String> {
        self.exec(Stdio::inherit(), Stdio::inherit()).map(drop)
    }

    /// Runs it with its standard output discarded and its errors on the terminal.
    pub(crate) fn quiet(self) -> Result<(), String> {
        self.exec(Stdio::null(), Stdio::inherit()).map(drop)
    }

    /// Its standard output; its errors go to the terminal.
    pub(crate) fn read(self) -> Result<String, String> {
        self.exec(Stdio::piped(), Stdio::inherit()).map(stdout)
    }

    /// Its standard output; its errors go only into the error, for checks that are retried.
    pub(crate) fn probe(self) -> Result<String, String> {
        self.exec(Stdio::piped(), Stdio::piped()).map(stdout)
    }

    /// Whether it succeeds, with nothing on the terminal.
    pub(crate) fn attempt(self) -> bool {
        self.spawn(Stdio::null(), Stdio::null())
            .is_ok_and(|output| output.status.success())
    }

    /// Runs it for at most [`REPORT`] with its output on standard error, as context for a failure,
    /// whatever it returns.
    pub(crate) fn report(mut self) {
        self.limit = self.limit.min(REPORT);
        if let Err(e) = self.spawn(std::io::stderr().into(), Stdio::inherit()) {
            crate::output::error(&e);
        }
    }

    /// Its whole output, whether it succeeds or not.
    pub(crate) fn output(self) -> Result<Output, String> {
        self.spawn(Stdio::piped(), Stdio::piped())
    }

    fn exec(self, out: Stdio, err: Stdio) -> Result<Output, String> {
        let shown = self.to_string();
        let output = self.spawn(out, err)?;
        if output.status.success() {
            return Ok(output);
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stderr = stderr.trim();
        if stderr.is_empty() {
            Err(format!("{shown} failed ({})", output.status))
        } else {
            Err(format!("{shown} failed ({}): {stderr}", output.status))
        }
    }

    fn spawn(self, out: Stdio, err: Stdio) -> Result<Output, String> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("running {self}: {e}"))?
            .block_on(self.finish(out, err))
    }

    /// Its output, unless it reaches the limit.
    async fn finish(self, out: Stdio, err: Stdio) -> Result<Output, String> {
        let shown = self.to_string();
        let mut command = tokio::process::Command::from(self.command);
        command
            .stdout(out)
            .stderr(err)
            .process_group(0)
            .kill_on_drop(true);
        if self.input.is_some() {
            command.stdin(Stdio::piped());
        }
        let (mut child, group) = {
            let mut running = running();
            let child = command
                .spawn()
                .map_err(|e| format!("running {shown}: {e}"))?;
            *running = child
                .id()
                .and_then(|id| i32::try_from(id).ok())
                .and_then(Pid::from_raw);
            (child, *running)
        };
        let stdin = child.stdin.take();
        let write = async {
            match (self.input, stdin) {
                (Some(input), Some(mut stdin)) => stdin.write_all(&input).await,
                _ => Ok(()),
            }
        };
        let mut done = pin!(async { tokio::join!(write, child.wait_with_output()) });
        let finished = tokio::time::timeout(self.limit, &mut done).await;
        if finished.is_err()
            && let Some(group) = group
        {
            // The child leaves its group only once it is waited for.
            let _ended = tokio::join!(
                stop(group, Signal::TERM),
                tokio::time::timeout(GRACE, &mut done)
            );
        }
        *running() = None;
        let (written, output) = finished
            .map_err(|_elapsed| format!("{shown} was stopped: it ran for {:?}", self.limit))?;
        let output = output.map_err(|e| format!("waiting for {shown}: {e}"))?;
        match written {
            Err(e) if output.status.success() => Err(format!("writing to {shown}: {e}")),
            _ => Ok(output),
        }
    }
}

impl fmt::Display for Cmd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "`{}", self.command.get_program().to_string_lossy())?;
        for arg in self.command.get_args() {
            write!(f, " {}", arg.to_string_lossy())?;
        }
        f.write_str("`")
    }
}

fn stdout(output: Output) -> String {
    String::from_utf8(output.stdout)
        .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// Asks `check` every two seconds until it succeeds or `timeout` passes; the error names what was
/// awaited and what `check` last said. A check that is under way at that time still ends: what
/// it runs is a [`Cmd`], which has a limit.
pub(crate) fn wait_for(
    what: &str,
    timeout: Duration,
    mut check: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let deadline = Instant::now() + timeout;
    loop {
        match check() {
            Ok(()) => return Ok(()),
            Err(last) if Instant::now() >= deadline => {
                return Err(format!(
                    "timed out after {}s waiting for {what}; last: {last}",
                    timeout.as_secs()
                ));
            }
            Err(_) => thread::sleep(POLL),
        }
    }
}

/// `bytes` random bytes in lower-case hex.
pub(crate) fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buffer = vec![0; bytes];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut random| random.read_exact(&mut buffer))
        .map_err(|e| format!("reading /dev/urandom: {e}"))?;
    let mut hex = String::with_capacity(bytes * 2);
    for byte in buffer {
        write!(hex, "{byte:02x}").map_err(|e| e.to_string())?;
    }
    Ok(hex)
}

/// Whether `tool` is a file in one of `PATH`'s directories.
pub(crate) fn on_path(tool: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(tool).is_file()))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Cmd, QUICK, random_hex, wait_for};

    #[test]
    fn a_failed_command_reports_its_line_and_errors() {
        let error = Cmd::new("sh", QUICK)
            .args(["-c", "echo gone >&2; exit 3"])
            .probe()
            .unwrap_err();
        assert!(error.contains("`sh -c echo gone >&2; exit 3`"), "{error}");
        assert!(error.ends_with(": gone"), "{error}");
    }

    #[test]
    fn a_command_that_never_ends_is_stopped_at_its_limit() {
        let error = Cmd::new("sleep", Duration::from_millis(100))
            .arg("600")
            .read()
            .unwrap_err();
        assert_eq!(error, "`sleep 600` was stopped: it ran for 100ms");
    }

    #[test]
    fn what_a_stopped_command_started_ends_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pid");
        let error = Cmd::new("sh", Duration::from_secs(1))
            .args(["-c", r#"sleep 600 & echo $! >"$0"; wait"#])
            .arg(&file)
            .read()
            .unwrap_err();
        assert!(error.contains("was stopped"), "{error}");
        let pid = std::fs::read_to_string(&file).unwrap();
        wait_for("the sleep to end", Duration::from_secs(20), || {
            let alive = Cmd::new("kill", QUICK).args(["-0", pid.trim()]).attempt();
            if alive {
                Err(format!("{pid} runs"))
            } else {
                Ok(())
            }
        })
        .unwrap();
    }

    #[test]
    fn input_reaches_the_command() {
        let out = Cmd::new("cat", QUICK).input("to cat").read().unwrap();
        assert_eq!(out, "to cat");
    }

    #[test]
    fn a_timeout_names_what_was_awaited_and_the_last_error() {
        let mut tries = 0;
        let error = wait_for("the answer", Duration::ZERO, || {
            tries += 1;
            Err(format!("try {tries}"))
        })
        .unwrap_err();
        assert_eq!(
            error,
            "timed out after 0s waiting for the answer; last: try 1"
        );
    }

    #[test]
    fn waiting_ends_when_the_check_succeeds() {
        wait_for("nothing", Duration::from_secs(60), || Ok(())).unwrap();
    }

    #[test]
    fn random_hex_is_hex_of_the_length_asked() {
        let one = random_hex(16).unwrap();
        assert_eq!(one.len(), 32);
        assert!(one.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(one, random_hex(16).unwrap());
    }
}
