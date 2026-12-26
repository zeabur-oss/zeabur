//! The only place `zeaburctl` writes to the terminal; everything else logs through `tracing`.

/// How a command prints its result and its error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Format {
    /// Text for a person; an error is one line `error: <detail>` on stderr.
    Text,
    /// One JSON document on stdout; an error is one JSON object on stderr.
    Json,
}

/// Writes an error message for the person at the terminal.
#[expect(
    clippy::print_stderr,
    reason = "this module is the binary's terminal output"
)]
pub(crate) fn error(message: &str) {
    eprintln!("error: {message}");
}

/// Writes a message for the person at the terminal.
#[expect(
    clippy::print_stderr,
    reason = "this module is the binary's terminal output"
)]
pub(crate) fn info(message: &str) {
    eprintln!("{message}");
}

/// Writes a command's result, such as `zeaburctl doctor`'s report, to standard output.
#[expect(
    clippy::print_stdout,
    reason = "this module is the binary's terminal output"
)]
pub(crate) fn report(text: &str) {
    print!("{text}");
}

/// Asks a question at the terminal and reads one line of the answer; `None` at the end of input.
#[expect(
    clippy::print_stderr,
    reason = "this module is the binary's terminal output"
)]
pub(crate) fn ask(question: &str) -> Option<String> {
    eprint!("{question}");
    let mut line = String::new();
    std::io::stdin().read_line(&mut line).ok()?;
    let answer = line.strip_suffix('\n')?;
    Some(answer.strip_suffix('\r').unwrap_or(answer).to_owned())
}
