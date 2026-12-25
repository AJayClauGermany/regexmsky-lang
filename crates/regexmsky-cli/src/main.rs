use clap::Parser;
use regexmsky::{Diagnostic, Host, Options, TraceEvent, compile};
use std::fs::{self, OpenOptions};
use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

/// Run a regexmsky program.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// The program to run
    #[arg(required_unless_present_any = ["eval", "prelude"])]
    file: Option<PathBuf>,
    /// Run this text instead of a file
    #[arg(short, long, value_name = "PROGRAM", conflicts_with = "file")]
    eval: Option<String>,
    /// Only report errors and warnings; don't run anything
    #[arg(short, long)]
    check: bool,
    /// Show every rewrite on stderr
    #[arg(short, long)]
    trace: bool,
    /// Show rewrites inside prelude functions too
    #[arg(short = 'T', long)]
    trace_all: bool,
    /// Never give up on a program that keeps rewriting
    #[arg(long)]
    no_limit: bool,
    /// Print the prelude and exit
    #[arg(long)]
    prelude: bool,
}

struct Console;

impl Host for Console {
    fn input(&mut self) -> Result<String, String> {
        let mut text = String::new();
        io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| e.to_string())?;
        Ok(text)
    }

    fn print(&mut self, text: &str) -> Result<(), String> {
        io::stdout()
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())
    }

    fn read(&mut self, path: &str) -> Result<String, String> {
        fs::read_to_string(path).map_err(|e| e.to_string())
    }

    fn write(&mut self, path: &str, text: &str, append: bool) -> Result<(), String> {
        OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(path)
            .and_then(|mut f| f.write_all(text.as_bytes()))
            .map_err(|e| e.to_string())
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    // Nested calls in a program are nested calls here, so leave plenty of room for them.
    std::thread::Builder::new()
        .stack_size(512 * 1024 * 1024)
        .spawn(move || run(args))
        .expect("the interpreter thread should start")
        .join()
        .unwrap_or(ExitCode::FAILURE)
}

fn run(args: Args) -> ExitCode {
    if args.prelude {
        print!("{}", regexmsky::PRELUDE);
        return ExitCode::SUCCESS;
    }
    let (name, source) = match (&args.file, args.eval) {
        (_, Some(mut text)) => {
            // Let one-liners leave off the last semicolon.
            if !text.trim_end().ends_with([';', '}']) {
                text.push(';');
            }
            ("<eval>".to_string(), text)
        }
        (Some(path), None) => match fs::read_to_string(path) {
            Ok(text) => (path.display().to_string(), text),
            Err(e) => {
                eprintln!("Couldn't read {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        },
        (None, None) => unreachable!("clap requires one of them"),
    };
    let color = io::stderr().is_terminal();
    let show = |d: &Diagnostic| eprint!("{}", d.render(&name, &source, color));

    let program = match compile(&source) {
        Ok((program, warnings)) => {
            warnings.iter().for_each(show);
            program
        }
        Err(errors) => {
            errors.iter().for_each(show);
            return ExitCode::FAILURE;
        }
    };
    if args.check {
        return ExitCode::SUCCESS;
    }
    let tracing = args.trace || args.trace_all;
    let mut options = Options {
        trace: if tracing { 100_000 } else { 0 },
        trace_prelude: args.trace_all,
        max_depth: 10_000,
        ..Options::default()
    };
    if args.no_limit {
        options.max_work = u64::MAX;
    }
    let (trace, result) = program.run(&mut Console, options);
    for event in &trace {
        eprintln!("{}", describe(event, color));
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            show(&error);
            ExitCode::FAILURE
        }
    }
}

/// `  fix add  47«8+25»6  →  …`
fn describe(event: &TraceEvent, color: bool) -> String {
    let (open, close) = if color {
        ("\x1b[7m", "\x1b[0m")
    } else {
        ("«", "»")
    };
    let mut before = String::new();
    let mut at = 0;
    for span in &event.spans {
        before += &event.before[at..span.start];
        before += open;
        before += &event.before[span.clone()];
        before += close;
        at = span.end;
    }
    before += &event.before[at..];
    let after: Vec<&str> = event.after.iter().map(|s| &**s).collect();
    let name = event.function.as_deref().unwrap_or("main");
    format!(
        "{}{name} {}: {before} → {}",
        "  ".repeat(event.depth),
        event.strategy.keyword(),
        after.join(", ")
    )
}
