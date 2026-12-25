//! The browser's view of the language: one function, with JSON on both sides.
//!
//! Positions are converted from bytes to UTF-16 code units, which is how JavaScript indexes strings.

use regexmsky::{Diagnostic, Memory, Options, Origin, Severity, Span, TraceEvent, compile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

/// Recorded strings are cut off here, so that a trace of long strings stays a reasonable size.
const MAX_TRACE_TEXT: usize = 2_000;

#[derive(Deserialize)]
struct Request {
    source: String,
    #[serde(default)]
    input: String,
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// How many rewrites to record.
    #[serde(default)]
    trace: usize,
    /// Record rewrites inside prelude functions too.
    #[serde(default)]
    trace_prelude: bool,
    /// Compile only.
    #[serde(default)]
    check: bool,
}

#[derive(Serialize, Default)]
struct Response {
    ok: bool,
    output: String,
    files: BTreeMap<String, String>,
    diagnostics: Vec<Problem>,
    trace: Vec<Rewrite>,
}

#[derive(Serialize)]
struct Problem {
    error: bool,
    message: String,
    label: Option<String>,
    help: Option<String>,
    /// Whether the position is in the prelude and not in the program.
    prelude: bool,
    start: usize,
    end: usize,
    line: usize,
    /// The whole report as plain text, with the code underlined.
    text: String,
}

#[derive(Serialize)]
struct Rewrite {
    function: Option<String>,
    depth: usize,
    strategy: &'static str,
    rules: Vec<String>,
    prelude: bool,
    start: usize,
    end: usize,
    /// The string before, in pieces. Every second piece is a match.
    before: Vec<String>,
    after: Vec<String>,
}

#[wasm_bindgen]
pub fn run(request: &str) -> String {
    let response = match serde_json::from_str(request) {
        Ok(request) => respond(request),
        Err(e) => return format!("{{\"ok\":false,\"fatal\":{:?}}}", e.to_string()),
    };
    serde_json::to_string(&response).expect("a response is plain data")
}

#[wasm_bindgen]
pub fn prelude() -> String {
    regexmsky::PRELUDE.to_string()
}

fn respond(request: Request) -> Response {
    let source = &request.source;
    let problem = |d: &Diagnostic| {
        let text = text_of(d.origin, source);
        let (start, end) = utf16(text, d.span);
        let before = &text[..d.span.start.min(text.len())];
        Problem {
            error: d.severity == Severity::Error,
            message: d.message.clone(),
            label: d.label.clone(),
            help: d.help.clone(),
            prelude: d.origin == Origin::Prelude,
            start,
            end,
            line: before.matches('\n').count() + 1,
            text: d.render("program", source, false),
        }
    };
    let (program, warnings) = match compile(source) {
        Ok(compiled) => compiled,
        Err(errors) => {
            return Response {
                diagnostics: errors.iter().map(problem).collect(),
                files: request.files,
                ..Response::default()
            };
        }
    };
    let mut diagnostics: Vec<Problem> = warnings.iter().map(problem).collect();
    let mut host = Memory {
        input: request.input,
        output: String::new(),
        files: request.files,
    };
    if request.check {
        return Response {
            ok: true,
            diagnostics,
            files: host.files,
            ..Response::default()
        };
    }
    let options = Options {
        trace: request.trace,
        trace_prelude: request.trace_prelude,
        ..Options::default()
    };
    let (trace, result) = program.run(&mut host, options);
    diagnostics.extend(result.as_ref().err().map(problem));
    Response {
        ok: result.is_ok(),
        output: host.output,
        files: host.files,
        diagnostics,
        trace: trace.iter().map(|event| rewrite(event, source)).collect(),
    }
}

fn text_of(origin: Origin, source: &str) -> &str {
    match origin {
        Origin::Prelude => regexmsky::PRELUDE,
        Origin::User => source,
    }
}

fn utf16(text: &str, span: Span) -> (usize, usize) {
    let units = |end: usize| text[..end.min(text.len())].encode_utf16().count();
    (units(span.start), units(span.end))
}

fn rewrite(event: &TraceEvent, source: &str) -> Rewrite {
    let mut before = Vec::new();
    let mut at = 0;
    for span in &event.spans {
        if at > MAX_TRACE_TEXT {
            break;
        }
        before.push(shorten(&event.before[at..span.start]));
        before.push(shorten(&event.before[span.clone()]));
        at = span.end;
    }
    before.push(shorten(&event.before[at..]));
    let (start, end) = utf16(text_of(event.origin, source), event.rule_span);
    Rewrite {
        function: event.function.clone(),
        depth: event.depth,
        strategy: event.strategy.keyword(),
        rules: event.rules.clone(),
        prelude: event.origin == Origin::Prelude,
        start,
        end,
        before,
        after: event.after.iter().map(|s| shorten(s)).collect(),
    }
}

fn shorten(s: &str) -> String {
    match s.char_indices().nth(MAX_TRACE_TEXT) {
        Some((end, _)) => format!("{}…", &s[..end]),
        None => s.to_string(),
    }
}
