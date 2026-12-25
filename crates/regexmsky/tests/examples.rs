//! The example programs, which are also the ones in the playground.

use regexmsky::{Memory, Options, compile};
use std::fs;
use std::path::PathBuf;

/// Run an example without a warning, and give back what it printed and the files.
fn run(name: &str) -> Memory {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let source = fs::read_to_string(dir.join(format!("{name}.rxm"))).unwrap();
    let show = |d: &regexmsky::Diagnostic| d.render(name, &source, false);
    let (program, warnings) = compile(&source).unwrap_or_else(|e| panic!("{}", show(&e[0])));
    if let Some(warning) = warnings.first() {
        panic!("{}", show(warning));
    }
    let mut host = Memory::default();
    let log = fs::read_to_string(dir.join("server.log")).unwrap();
    host.files.insert("server.log".into(), log);
    if let Err(e) = program.run(&mut host, Options::default()).1 {
        panic!("{}", show(&e));
    }
    host
}

#[track_caller]
fn prints(name: &str, expected: &[&str]) {
    assert_eq!(run(name).output.lines().collect::<Vec<_>>(), expected);
}

#[test]
fn hello() {
    prints(
        "hello",
        &[
            "hello world",
            "heLL0 w0rLd",
            "world, hello!",
            "Ada",
            "Grace",
            "Barbara",
            "(a)(b)",
        ],
    );
}

#[test]
fn addition() {
    prints(
        "addition",
        &["IIIIIII", "21", "734", "100000000000000000000"],
    );
}

#[test]
fn types() {
    prints(
        "types",
        &[
            "12:05am", "9:30am", "12:00pm", "6:45pm", "true", "false", "false", "true", "false",
            "7:15am", "11:59pm",
        ],
    );
}

#[test]
fn log() {
    let host = run("log");
    assert!(host.output.starts_with("7 lines, 2 errors\n"));
    assert!(host.output.ends_with("\n961ms spent in total\n"));
    assert!(host.files["errors.md"].contains("- session store unavailable (at 09:16:02)\n"));
    assert!(host.files["public.log"].contains("for x.x.x.20\n"));
}

#[test]
fn sort() {
    prints("sort", &["4 5 8 9 15 26 31 35"]);
}

#[test]
fn binary() {
    prints(
        "binary",
        &["0", "1", "42", "255", "0", "1", "101010", "11111111"],
    );
}

#[test]
fn fizzbuzz() {
    let host = run("fizzbuzz");
    assert!(host.output.starts_with("1\n2\nFizz\n4\nBuzz\nFizz\n7\n"));
    assert!(
        host.output
            .ends_with("14\nFizzBuzz\n16\n17\nFizz\n19\nBuzz\n")
    );
}

#[test]
fn calculator() {
    prints("calculator", &["14", "20", "43", "658"]);
}
