//! Running programs.
//!
//! A value is a list of strings. A lone string is a list of one, and everything except `join` works
//! on the strings of a list separately, so there is never a need to map over one.

use crate::ast::{Span, Strategy};
use crate::compile::*;
use crate::diag::{Diagnostic, Origin, quote};
use fancy_regex::Captures;
use std::ops::Range;
use std::rc::Rc;

/// Where strings come from and go to.
pub trait Host {
    fn input(&mut self) -> Result<String, String>;
    fn print(&mut self, text: &str) -> Result<(), String>;
    fn read(&mut self, path: &str) -> Result<String, String>;
    fn write(&mut self, path: &str, text: &str, append: bool) -> Result<(), String>;
}

/// Limits that turn a runaway program into an error.
#[derive(Clone, Debug)]
pub struct Options {
    /// How much text all rewrites and calls together may go through, in bytes. Counting bytes and
    /// not rewrites also stops a string that keeps growing, where each rewrite is slower than the
    /// last.
    pub max_work: u64,
    /// How deeply expressions and pipelines may be nested while running, which is what uses up the
    /// interpreter's stack. A function that calls itself typically adds 2 to 6 for each call.
    /// The default is safe on a browser's stack of about 1 MB, which overflows from 1,000 or so.
    pub max_depth: usize,
    /// The longest a single string, or list of strings, may get.
    pub max_bytes: usize,
    /// How many rewrites to record. Zero turns tracing off.
    pub trace: usize,
    /// Whether to record rewrites inside the prelude's functions as well.
    pub trace_prelude: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            max_work: 1 << 30,
            max_depth: 700,
            max_bytes: 64 * 1024 * 1024,
            trace: 0,
            trace_prelude: false,
        }
    }
}

/// One recorded rewrite. For `each`, this is a whole pass and `spans` has every match in it.
#[derive(Clone, Debug)]
pub struct TraceEvent {
    pub function: Option<String>,
    /// How many function calls deep this happened.
    pub depth: usize,
    pub strategy: Strategy,
    /// The pattern that matched, or for `each` the distinct patterns that did.
    pub rules: Vec<String>,
    pub origin: Origin,
    /// Where the rule is in the program.
    pub rule_span: Span,
    pub before: Rc<str>,
    pub spans: Vec<Range<usize>>,
    pub after: Vec<Rc<str>>,
}

type Value = Vec<Rc<str>>;
type Result<T, E = Diagnostic> = std::result::Result<T, E>;

/// What the rules around an expression captured.
struct Env<'a> {
    groups: Vec<Rc<str>>,
    parent: Option<&'a Env<'a>>,
}

pub(crate) struct Machine<'p> {
    program: &'p Program,
    host: &'p mut dyn Host,
    options: Options,
    globals: Vec<Option<Value>>,
    input: Option<Rc<str>>,
    work: u64,
    steps: u64,
    depth: usize,
    /// The functions being called, innermost last.
    calls: Vec<usize>,
    origin: Origin,
    pub trace: Vec<TraceEvent>,
}

impl<'p> Machine<'p> {
    pub fn new(program: &'p Program, host: &'p mut dyn Host, options: Options) -> Self {
        Machine {
            program,
            host,
            options,
            globals: vec![None; program.globals],
            input: None,
            work: 0,
            steps: 0,
            depth: 0,
            calls: Vec::new(),
            origin: Origin::User,
            trace: Vec::new(),
        }
    }

    pub fn run(&mut self) -> Result<()> {
        for step in &self.program.steps {
            match step {
                Step::Let(id, e) => self.globals[*id] = Some(self.expr(e, None)?),
                Step::Expr(e) => drop(self.expr(e, None)?),
            }
        }
        Ok(())
    }

    fn error(&self, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::error(self.origin, span, message)
    }

    fn step(&mut self, span: Span, current: &str, cost: usize) -> Result<()> {
        /// What a step costs regardless of its text.
        const BASE: u64 = 256;
        self.steps += 1;
        self.work += BASE + cost as u64;
        if self.work > self.options.max_work {
            return Err(self
                .error(span, format!("Gave up after {} rewrites", self.steps))
                .label(format!("still working on {}", quote(current)))
                .help("a `fix` only stops when none of its rules change the string any more"));
        }
        Ok(())
    }

    fn step_all(&mut self, span: Span, value: &[Rc<str>]) -> Result<()> {
        let first = value.first().map_or("", |s| s);
        self.step(span, first, value.iter().map(|s| s.len()).sum())
    }

    fn check_size(&self, bytes: usize, span: Span) -> Result<()> {
        if bytes > self.options.max_bytes {
            return Err(self.error(span, "The string grew too large").label(format!(
                "this makes more than {} bytes",
                self.options.max_bytes
            )));
        }
        Ok(())
    }

    fn enter(&mut self, span: Span) -> Result<()> {
        self.depth += 1;
        if self.depth <= self.options.max_depth {
            return Ok(());
        }
        let name = self.calls.last().map(|&id| &self.program.fns[id].name);
        Err(self
            .error(span, "Too many nested calls")
            .label(match name {
                Some(name) => format!("`{name}` is {} calls deep", self.calls.len()),
                None => "this is nested too deeply".into(),
            })
            .help("a `fix` can repeat a rewrite without nesting"))
    }

    // ---- expressions ----

    fn expr(&mut self, e: &CExpr, env: Option<&Env>) -> Result<Value> {
        self.enter(e.span)?;
        let value = self.expr_inner(e, env)?;
        self.depth -= 1;
        Ok(value)
    }

    fn expr_inner(&mut self, e: &CExpr, env: Option<&Env>) -> Result<Value> {
        Ok(match &e.kind {
            CKind::Str(s) => vec![s.clone()],
            CKind::Capture { up, group } => {
                let mut env = env.expect("captures are only compiled inside rules");
                for _ in 0..*up {
                    env = env
                        .parent
                        .expect("the compiler counted the enclosing rules");
                }
                vec![env.groups[*group].clone()]
            }
            CKind::Global(id, name) => match &self.globals[*id] {
                Some(value) => value.clone(),
                None => {
                    return Err(self
                        .error(e.span, format!("`{name}` is used before its definition"))
                        .label("it has no value yet"));
                }
            },
            CKind::Call(id, arg) => {
                let arg = self.expr(arg, env)?;
                self.call(*id, arg, e.span)?
            }
            CKind::Concat(parts) => {
                let mut out = Joiner::new();
                for part in parts {
                    let value = self.expr(part, env)?;
                    self.append(&mut out, &value, part.span)?;
                }
                out.finish()
            }
            CKind::List(parts) => {
                let mut out = Vec::new();
                for part in parts {
                    out.extend(self.expr(part, env)?);
                }
                out
            }
            CKind::Pipe(head, stages) => {
                let value = self.expr(head, env)?;
                self.stages(stages, value, env)?
            }
            CKind::Input => {
                if self.input.is_none() {
                    let text = self
                        .host
                        .input()
                        .map_err(|m| self.error(e.span, "Couldn't read the input").label(m))?;
                    self.input = Some(text.into());
                }
                self.input.iter().cloned().collect()
            }
            CKind::Read(path) => {
                let paths = self.expr(path, env)?;
                let mut out = Vec::new();
                for path in paths {
                    let text = self.host.read(&path).map_err(|m| {
                        self.error(e.span, format!("Couldn't read {}", quote(&path)))
                            .label(m)
                    })?;
                    out.push(text.into());
                }
                out
            }
        })
    }

    #[inline(never)]
    fn append(&self, out: &mut Joiner, value: &[Rc<str>], span: Span) -> Result<()> {
        out.push(value).map_err(|(left, right)| {
            self.error(span, "These lists have different lengths")
                .label(format!(
                    "this has {right} strings, but what's before it has {left}"
                ))
                .help("joining works on lists of equal length, or on a list and a single string")
        })?;
        self.check_size(out.bytes(), span)
    }

    #[inline(never)]
    fn call(&mut self, id: usize, value: Value, span: Span) -> Result<Value> {
        let func = &self.program.fns[id];
        self.step_all(span, &value)?;
        if let Some(sig) = &func.sig {
            for s in &value {
                if !self.matches(&sig.input, s, span)? {
                    return Err(self
                        .error(span, format!("`{}` can't take {}", func.name, quote(s)))
                        .label(format!("this must match {}", sig.input.text)));
                }
            }
        }
        let caller = std::mem::replace(&mut self.origin, func.origin);
        self.calls.push(id);
        let result = self.stages(&func.body, value, None);
        self.calls.pop();
        self.origin = caller;
        let result = result?;
        if let Some(sig) = &func.sig {
            for s in &result {
                if !self.matches(&sig.output, s, span)? {
                    return Err(self
                        .error(
                            span,
                            format!(
                                "`{}` broke its promise: it returned {}",
                                func.name,
                                quote(s)
                            ),
                        )
                        .label(format!("its result must match {}", sig.output.text)));
                }
            }
        }
        Ok(result)
    }

    fn matches(&self, ty: &Checked, s: &str, span: Span) -> Result<bool> {
        self.engine(ty.matcher.re.is_match(s), span)
    }

    /// Report a match that the regex engine gave up on, which takes catastrophic backtracking.
    fn engine<T>(&self, result: fancy_regex::Result<T>, span: Span) -> Result<T> {
        result.map_err(|e| {
            self.error(span, "The regex engine gave up on this pattern")
                .label(e.to_string())
        })
    }

    // ---- stages ----

    fn stages(&mut self, stages: &[CStage], mut value: Value, env: Option<&Env>) -> Result<Value> {
        for stage in stages {
            self.enter(stage.span)?;
            value = self.stage(stage, value, env)?;
            self.depth -= 1;
        }
        Ok(value)
    }

    #[inline(never)]
    fn stage(&mut self, stage: &CStage, value: Value, env: Option<&Env>) -> Result<Value> {
        let span = stage.span;
        match &stage.kind {
            CStageKind::Call(id) => self.call(*id, value, span),
            CStageKind::Rules(strategy, rules) => {
                let mut out = Vec::with_capacity(value.len());
                for s in value {
                    match strategy {
                        Strategy::Match | Strategy::Once => {
                            match self.once(*strategy, rules, &s, env)? {
                                Some(result) => out.extend(result),
                                None => out.push(s),
                            }
                        }
                        Strategy::Each => out.extend(self.each(rules, s, env)?),
                        Strategy::Fix => self.fix(rules, s, env, &mut out)?,
                    }
                }
                Ok(out)
            }
            CStageKind::FixPipe(stages) => {
                let mut value = value;
                loop {
                    self.step_all(span, &value)?;
                    let next = self.stages(stages, value.clone(), env)?;
                    if next == value {
                        return Ok(value);
                    }
                    value = next;
                }
            }
            CStageKind::Find(matcher) => {
                let mut out = Vec::new();
                for s in value {
                    for m in matcher.re.find_iter(&*s) {
                        out.push(self.engine(m, span)?.as_str().into());
                    }
                }
                Ok(out)
            }
            CStageKind::Split(matcher) => {
                let mut out: Value = Vec::new();
                for s in value {
                    let mut start = 0;
                    for m in matcher.re.find_iter(&*s) {
                        let m = self.engine(m, span)?;
                        // Splitting on nothing means between characters, not before the first.
                        if m.start() == m.end() && (m.start() == 0 || m.end() == s.len()) {
                            continue;
                        }
                        out.push(s[start..m.start()].into());
                        start = m.end();
                    }
                    out.push(s[start..].into());
                }
                Ok(out)
            }
            CStageKind::Filter { matcher, keep } => {
                let mut out = Vec::new();
                for s in value {
                    if self.engine(matcher.re.is_match(&*s), span)? == *keep {
                        out.push(s);
                    }
                }
                Ok(out)
            }
            CStageKind::Is(matcher) => value
                .iter()
                .map(|s| {
                    Ok(self
                        .engine(matcher.re.is_match(&**s), span)?
                        .to_string()
                        .into())
                })
                .collect(),
            CStageKind::As(ty) => {
                for s in &value {
                    if !self.matches(ty, s, span)? {
                        return Err(self
                            .error(span, format!("{} has the wrong type", quote(s)))
                            .label(format!("this must match {}", ty.text)));
                    }
                }
                Ok(value)
            }
            CStageKind::Join(separator) => {
                let separators = self.expr(separator, env)?;
                separators
                    .iter()
                    .map(|sep| {
                        let gaps = value.len().saturating_sub(1) * sep.len();
                        self.check_size(value.iter().map(|s| s.len()).sum::<usize>() + gaps, span)?;
                        Ok(value.join(sep).into())
                    })
                    .collect()
            }
            CStageKind::Print => {
                for s in &value {
                    self.host
                        .print(&line(s))
                        .map_err(|m| self.error(span, "Couldn't print").label(m))?;
                }
                Ok(value)
            }
            CStageKind::Write { path, append } => {
                let text: String = value.iter().map(|s| line(s)).collect();
                for path in self.expr(path, env)? {
                    self.host.write(&path, &text, *append).map_err(|m| {
                        self.error(span, format!("Couldn't write {}", quote(&path)))
                            .label(m)
                    })?;
                }
                Ok(value)
            }
        }
    }

    // ---- rewriting ----
    //
    // These, like `call` and `stage`, are on the path from a function to itself. Keeping them separate
    // keeps the room they need for their variables off the stack while another one runs.

    #[inline(never)]
    fn replacement(
        &mut self,
        rule: &CRule,
        captures: &Captures<'_, str>,
        env: Option<&Env>,
    ) -> Result<Value> {
        let env = Env {
            groups: captures
                .iter()
                .map(|m| m.map_or("", |m| m.as_str()).into())
                .collect(),
            parent: env,
        };
        self.expr(&rule.replacement, Some(&env))
    }

    /// Rewrite the leftmost match of the first rule that has one.
    #[inline(never)]
    fn once(
        &mut self,
        strategy: Strategy,
        rules: &[CRule],
        s: &Rc<str>,
        env: Option<&Env>,
    ) -> Result<Option<Value>> {
        for rule in rules {
            let Some(captures) = self.engine(rule.matcher.re.captures(&**s), rule.span)? else {
                continue;
            };
            self.step(rule.span, s, s.len())?;
            let hit = captures.get(0).expect("group 0 always matches").range();
            let new = self.replacement(rule, &captures, env)?;
            let mut out = Joiner::new();
            out.push_str(&s[..hit.start]);
            self.append(&mut out, &new, rule.replacement.span)?;
            out.push_str(&s[hit.end..]);
            let after = out.finish();
            self.record(strategy, &[rule], s, vec![hit], &after);
            return Ok(Some(after));
        }
        Ok(None)
    }

    /// Rewrite every match in one pass. Where rules compete, the leftmost match wins, then the
    /// first rule. All of them see the original string, not each other's results.
    #[inline(never)]
    fn each(&mut self, rules: &[CRule], s: Rc<str>, env: Option<&Env>) -> Result<Value> {
        enum Next<'t> {
            Unknown,
            At(Captures<'t, str>, Range<usize>),
            Never,
        }
        let mut next: Vec<Next> = rules.iter().map(|_| Next::Unknown).collect();
        let mut out = Joiner::new();
        let mut spans = Vec::new();
        let mut used: Vec<&CRule> = Vec::new();
        let mut copied = 0;
        // Where to look next. After an empty match this is one character past `copied`.
        let mut from = 0;
        while from <= s.len() {
            let mut best: Option<usize> = None;
            for (i, rule) in rules.iter().enumerate() {
                let stale = match &next[i] {
                    Next::Unknown => true,
                    Next::At(_, hit) => hit.start < from,
                    Next::Never => false,
                };
                if stale {
                    let found = rule.matcher.re.captures_from_pos(&*s, from);
                    next[i] = match self.engine(found, rule.span)? {
                        Some(c) => {
                            let hit = c.get(0).expect("group 0 always matches").range();
                            Next::At(c, hit)
                        }
                        None => Next::Never,
                    };
                }
                if let Next::At(_, hit) = &next[i]
                    && best.is_none_or(
                        |b| matches!(&next[b], Next::At(_, other) if hit.start < other.start),
                    )
                {
                    best = Some(i);
                }
            }
            let Some(i) = best else { break };
            let Next::At(captures, hit) = std::mem::replace(&mut next[i], Next::Unknown) else {
                unreachable!("the best rule has a match")
            };
            let after_char = |at: usize| at + s[at..].chars().next().map_or(1, char::len_utf8);
            // Like other engines, don't match nothing right behind the previous match.
            if hit.is_empty()
                && spans
                    .last()
                    .is_some_and(|p: &Range<usize>| p.end == hit.start)
            {
                from = after_char(hit.start);
                continue;
            }
            let rule = &rules[i];
            // The pass over the string is paid for once, by the first match.
            let cost = if spans.is_empty() { s.len() } else { 0 };
            self.step(rule.span, &s, cost)?;
            let new = self.replacement(rule, &captures, env)?;
            out.push_str(&s[copied..hit.start]);
            self.append(&mut out, &new, rule.replacement.span)?;
            copied = hit.end;
            from = if hit.is_empty() {
                after_char(hit.end)
            } else {
                hit.end
            };
            if !used.iter().any(|r| std::ptr::eq(*r, rule)) {
                used.push(rule);
            }
            spans.push(hit);
        }
        if spans.is_empty() {
            return Ok(vec![s]);
        }
        out.push_str(&s[copied..]);
        let after = out.finish();
        self.record(Strategy::Each, &used, &s, spans, &after);
        Ok(after)
    }

    /// Repeat `once` until it changes nothing. If a rewrite makes several strings, each of them is
    /// rewritten further on its own.
    #[inline(never)]
    fn fix(
        &mut self,
        rules: &[CRule],
        s: Rc<str>,
        env: Option<&Env>,
        out: &mut Value,
    ) -> Result<()> {
        let mut todo = vec![s];
        while let Some(s) = todo.pop() {
            match self.once(Strategy::Fix, rules, &s, env)? {
                Some(next) if next.len() != 1 || next[0] != s => {
                    todo.extend(next.into_iter().rev())
                }
                _ => out.push(s),
            }
        }
        Ok(())
    }

    fn record(
        &mut self,
        strategy: Strategy,
        rules: &[&CRule],
        before: &Rc<str>,
        spans: Vec<Range<usize>>,
        after: &Value,
    ) {
        let hidden = self.origin == Origin::Prelude && !self.options.trace_prelude;
        if hidden || self.trace.len() >= self.options.trace {
            return;
        }
        self.trace.push(TraceEvent {
            function: self
                .calls
                .last()
                .map(|&id| self.program.fns[id].name.clone()),
            depth: self.calls.len(),
            strategy,
            rules: rules.iter().map(|r| r.text.clone()).collect(),
            origin: self.origin,
            rule_span: rules[0].span,
            before: before.clone(),
            spans,
            after: after.clone(),
        });
    }
}

/// A string as a line of output: exactly one newline at the end, whether or not it had one.
fn line(s: &str) -> String {
    if s.ends_with('\n') {
        s.to_string()
    } else {
        format!("{s}\n")
    }
}

/// Concatenates lists of strings elementwise, where a list of one goes with any length.
struct Joiner(Vec<String>);

impl Joiner {
    fn new() -> Self {
        Joiner(vec![String::new()])
    }

    fn bytes(&self) -> usize {
        self.0.iter().map(String::len).sum()
    }

    fn push_str(&mut self, s: &str) {
        for out in &mut self.0 {
            out.push_str(s);
        }
    }

    /// Fails with both lengths if they don't go together.
    fn push(&mut self, value: &[Rc<str>]) -> Result<(), (usize, usize)> {
        match (self.0.len(), value.len()) {
            (_, 1) => self.push_str(&value[0]),
            // Joining to an empty list leaves nothing, which is how a rule deletes a string.
            (0, _) | (_, 0) => self.0.clear(),
            (1, n) => {
                let first = self.0.remove(0);
                self.0 = vec![first; n];
                return self.push(value);
            }
            (a, b) if a != b => return Err((a, b)),
            _ => {
                for (out, s) in self.0.iter_mut().zip(value) {
                    out.push_str(s);
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Value {
        self.0.into_iter().map(Rc::from).collect()
    }
}
