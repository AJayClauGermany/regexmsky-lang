//! Syntax tree to program: resolves names, compiles patterns and checks types where it can.

use crate::ast::*;
use crate::diag::{Diagnostic, Origin, Severity, quote};
use crate::pattern::{self, Matcher, POMSKY_NAMES, TypeDef};
use crate::types::{Relation, Type};
use std::collections::HashMap;
use std::rc::Rc;

pub struct Program {
    pub(crate) fns: Vec<Func>,
    pub(crate) steps: Vec<Step>,
    pub(crate) globals: usize,
}

pub(crate) struct Func {
    pub name: String,
    pub origin: Origin,
    pub sig: Option<Sig>,
    pub body: Vec<CStage>,
}

pub(crate) struct Sig {
    pub input: Checked,
    pub output: Checked,
}

/// A pattern that strings are checked against, with its text for messages.
pub(crate) struct Checked {
    pub matcher: Matcher,
    pub text: String,
    ty: Option<Type>,
}

pub(crate) enum Step {
    Let(usize, CExpr),
    Expr(CExpr),
}

pub(crate) struct CExpr {
    pub kind: CKind,
    pub span: Span,
}

pub(crate) enum CKind {
    Str(Rc<str>),
    /// A capture group, counted outwards through the enclosing rules.
    Capture {
        up: usize,
        group: usize,
    },
    Global(usize, String),
    Call(usize, Box<CExpr>),
    Concat(Vec<CExpr>),
    List(Vec<CExpr>),
    Pipe(Box<CExpr>, Vec<CStage>),
    Input,
    Read(Box<CExpr>),
}

pub(crate) struct CStage {
    pub kind: CStageKind,
    pub span: Span,
}

pub(crate) enum CStageKind {
    Call(usize),
    Rules(Strategy, Vec<CRule>),
    FixPipe(Vec<CStage>),
    Find(Matcher),
    Split(Matcher),
    Filter { matcher: Matcher, keep: bool },
    Is(Matcher),
    As(Checked),
    Join(CExpr),
    Print,
    Write { path: CExpr, append: bool },
}

pub(crate) struct CRule {
    pub matcher: Matcher,
    pub replacement: CExpr,
    pub text: String,
    pub span: Span,
}

#[derive(Clone)]
enum TypeState {
    Pending(usize),
    Active,
    Done(Rc<TypeDef>),
    /// It has an error that was already reported.
    Failed,
}

#[derive(Default)]
struct Scope {
    types: HashMap<String, TypeState>,
    fns: HashMap<String, usize>,
    globals: HashMap<String, usize>,
}

pub(crate) struct Compiler {
    program: Program,
    scope: Scope,
    origin: Origin,
    /// The signature of each function that has one.
    sigs: Vec<Option<StaticSig>>,
    global_types: Vec<Option<Type>>,
    pub diagnostics: Vec<Diagnostic>,
}

/// The types that go in and come out, and the text of the first for messages.
type StaticSig = (Known, Known, String);

/// The static type of an expression, or `None` if nothing is known about it.
type Known = Option<Type>;

/// The capture names of the rules around an expression, innermost last.
type Frames<'a> = Vec<&'a Matcher>;

impl Compiler {
    pub fn new() -> Self {
        Compiler {
            program: Program {
                fns: Vec::new(),
                steps: Vec::new(),
                globals: 0,
            },
            scope: Scope::default(),
            origin: Origin::Prelude,
            sigs: Vec::new(),
            global_types: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    pub fn finish(self) -> Result<(Program, Vec<Diagnostic>), Vec<Diagnostic>> {
        if self
            .diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error)
        {
            return Err(self.diagnostics);
        }
        Ok((self.program, self.diagnostics))
    }

    fn error(&self, span: Span, message: impl Into<String>) -> Diagnostic {
        Diagnostic::error(self.origin, span, message)
    }

    /// Compile one source file. Its definitions may use, and may replace, those of earlier files.
    /// What an earlier file says keeps its meaning either way, because it is already resolved.
    pub fn module(&mut self, items: &[Item], origin: Origin) {
        self.origin = origin;
        self.declare(items);
        for i in 0..items.len() {
            if let Item::Type { name, .. } = &items[i]
                && let Err(d) = self.resolve_type(items, &name.text, name.span)
            {
                self.diagnostics.push(d);
            }
        }
        // Signatures come first, so that functions can call each other in any order.
        for item in items {
            if let Item::Fn { name, sig, .. } = item {
                let id = self.scope.fns[&name.text];
                self.signature(items, id, sig.as_ref());
            }
        }
        // Then the statements, so that function bodies know the types of global names.
        for item in items {
            let step = match item {
                Item::Let { name, value } => {
                    let id = self.scope.globals[&name.text];
                    self.expr(items, value, &mut Vec::new()).map(|(e, ty)| {
                        self.global_types[id] = ty;
                        Step::Let(id, e)
                    })
                }
                Item::Expr(e) => self
                    .expr(items, e, &mut Vec::new())
                    .map(|(e, _)| Step::Expr(e)),
                _ => continue,
            };
            match step {
                Ok(step) => self.program.steps.push(step),
                Err(d) => self.diagnostics.push(d),
            }
        }
        for item in items {
            if let Item::Fn { name, body, .. } = item {
                let id = self.scope.fns[&name.text];
                let input = self.sigs[id].as_ref().and_then(|s| s.0.clone());
                match self.stages(items, body, input, &mut Vec::new()) {
                    Ok((body, ty)) => {
                        self.program.fns[id].body = body;
                        self.check_output(id, name.span, ty);
                    }
                    Err(d) => self.diagnostics.push(d),
                }
            }
        }
        self.check_statements_do_something();
    }

    fn declare(&mut self, items: &[Item]) {
        let mut seen: HashMap<(u8, &str), ()> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            let (kind, what, name) = match item {
                Item::Type { name, .. } => (0, "type", name),
                Item::Fn { name, .. } => (1, "function", name),
                Item::Let { name, .. } => (2, "name", name),
                Item::Expr(_) => continue,
            };
            if seen.insert((kind, &name.text), ()).is_some() {
                let d = self
                    .error(
                        name.span,
                        format!("The {what} `{}` is defined twice", name.text),
                    )
                    .label("already defined above");
                self.diagnostics.push(d);
                continue;
            }
            let key = name.text.clone();
            match item {
                Item::Type { .. } => {
                    if POMSKY_NAMES.contains(&name.text.as_str()) {
                        let d = self
                            .error(name.span, format!("`{}` can't name a type", name.text))
                            .label("this already means something in patterns");
                        self.diagnostics.push(d);
                        continue;
                    }
                    self.scope.types.insert(key, TypeState::Pending(i));
                }
                Item::Fn { .. } => {
                    self.scope.fns.insert(key, self.program.fns.len());
                    self.program.fns.push(Func {
                        name: name.text.clone(),
                        origin: self.origin,
                        sig: None,
                        body: Vec::new(),
                    });
                    self.sigs.push(None);
                }
                Item::Let { .. } => {
                    self.scope.globals.insert(key, self.program.globals);
                    self.program.globals += 1;
                    self.global_types.push(None);
                }
                Item::Expr(_) => {}
            }
        }
    }

    // ---- patterns and types ----

    fn resolve_type(
        &mut self,
        items: &[Item],
        name: &str,
        span: Span,
    ) -> Result<Option<Rc<TypeDef>>, Diagnostic> {
        let index = match self.scope.types.get(name) {
            None | Some(TypeState::Failed) => return Ok(None),
            Some(TypeState::Done(ty)) => return Ok(Some(ty.clone())),
            Some(TypeState::Active) => {
                return Err(self
                    .error(span, format!("Type `{name}` is defined in terms of itself"))
                    .help(
                        "types are regexes, which can't be recursive; for nesting, a pattern can \
                         use Pomsky's `recursion`",
                    ));
            }
            Some(TypeState::Pending(index)) => *index,
        };
        let Item::Type { pattern, .. } = &items[index] else {
            unreachable!("only types are declared as types")
        };
        self.scope.types.insert(name.into(), TypeState::Active);
        let origin = self.origin;
        let result = pattern::compile_type(name, pattern, origin, &mut |n, s| {
            self.resolve_type(items, n, s)
        });
        let (state, result) = match result {
            Ok(ty) => {
                let ty = Rc::new(ty);
                (TypeState::Done(ty.clone()), Ok(Some(ty)))
            }
            Err(d) => (TypeState::Failed, Err(d)),
        };
        self.scope.types.insert(name.into(), state);
        result
    }

    fn matcher(
        &mut self,
        items: &[Item],
        pattern: &Pattern,
        whole: bool,
    ) -> Result<Matcher, Diagnostic> {
        let origin = self.origin;
        pattern::compile(pattern, whole, origin, &mut |n, s| {
            self.resolve_type(items, n, s)
        })
    }

    fn checked(&mut self, items: &[Item], pattern: &Pattern) -> Result<Checked, Diagnostic> {
        let matcher = self.matcher(items, pattern, true)?;
        Ok(Checked {
            ty: Type::of_regex(&matcher.regex),
            matcher,
            text: pattern.text.clone(),
        })
    }

    fn signature(&mut self, items: &[Item], id: usize, sig: Option<&(Pattern, Pattern)>) {
        let Some((input, output)) = sig else { return };
        match (self.checked(items, input), self.checked(items, output)) {
            (Ok(input), Ok(output)) => {
                self.sigs[id] = Some((input.ty.clone(), output.ty.clone(), input.text.clone()));
                self.program.fns[id].sig = Some(Sig { input, output });
            }
            (input, output) => {
                self.diagnostics.extend(input.err());
                self.diagnostics.extend(output.err());
            }
        }
    }

    // ---- static checks ----

    /// Check a string of type `given` being passed to function `id`.
    fn check_call(&mut self, id: usize, span: Span, given: &Known) -> Result<Known, Diagnostic> {
        let Some((input, output, text)) = self.sigs[id].clone() else {
            return Ok(None);
        };
        let relation = match (given, &input) {
            (Some(given), Some(input)) => given.relation(input),
            _ => None,
        };
        let name = &self.program.fns[id].name;
        match relation {
            Some(Relation::Disjoint { example }) => {
                return Err(self
                    .error(span, format!("`{name}` can never accept this"))
                    .label(format!("here it can be given {}", quote(&example)))
                    .help(format!("`{name}` takes a string that matches {text}")));
            }
            Some(Relation::Overlap { outside }) => {
                let d = Diagnostic::warning(
                    self.origin,
                    span,
                    format!("`{name}` might not accept this"),
                )
                .label(format!("here it could be given {}", quote(&outside)))
                .help(format!(
                    "`{name}` takes a string that matches {text}; it is checked when the program runs"
                ));
                self.diagnostics.push(d);
            }
            _ => {}
        }
        Ok(output)
    }

    fn check_output(&mut self, id: usize, span: Span, actual: Known) {
        let func = &self.program.fns[id];
        let Some(sig) = &func.sig else { return };
        let (Some(actual), Some(declared)) = (actual, &sig.output.ty) else {
            return;
        };
        if let Some(Relation::Disjoint { example }) = actual.relation(declared) {
            let d = self
                .error(
                    span,
                    format!("`{}` never returns what it promises", func.name),
                )
                .label(format!("this can return {}, for example", quote(&example)))
                .help(format!(
                    "its signature promises a string that matches {}",
                    sig.output.text
                ));
            self.diagnostics.push(d);
        }
    }

    /// A statement without `print` or `write` is almost certainly missing one.
    fn check_statements_do_something(&mut self) {
        let fns = &self.program.fns;
        let mut effects = vec![false; fns.len()];
        loop {
            let next: Vec<bool> = fns
                .iter()
                .map(|f| f.body.iter().any(|s| stage_acts(s, &effects)))
                .collect();
            if next == effects {
                break;
            }
            effects = next;
        }
        let idle: Vec<Span> = self
            .program
            .steps
            .iter()
            .filter_map(|step| match step {
                Step::Expr(e) if !expr_acts(e, &effects) => Some(e.span),
                _ => None,
            })
            .collect();
        for span in idle {
            let d = Diagnostic::warning(self.origin, span, "This result is never used")
                .label("computed, then thrown away")
                .help("add `| print` to see it");
            self.diagnostics.push(d);
        }
    }

    // ---- expressions ----

    fn expr<'a>(
        &mut self,
        items: &[Item],
        expr: &Expr,
        frames: &mut Frames<'a>,
    ) -> Result<(CExpr, Known), Diagnostic> {
        let (kind, ty) = match &expr.kind {
            ExprKind::Str(s) => (CKind::Str(s.as_str().into()), Some(Type::literal(s))),
            ExprKind::Name(name) => self.name(name, expr.span, frames)?,
            ExprKind::Call(name, arg) => {
                let id = self.function(name)?;
                let (arg, given) = self.expr(items, arg, frames)?;
                let ty = self.check_call(id, arg.span, &given)?;
                (CKind::Call(id, Box::new(arg)), ty)
            }
            ExprKind::Concat(parts) => {
                let (parts, types) = self.exprs(items, parts, frames)?;
                let ty = types.and_then(|t| Type::concat(&t));
                (CKind::Concat(parts), ty)
            }
            ExprKind::List(parts) => {
                let (parts, types) = self.exprs(items, parts, frames)?;
                let ty = types.and_then(|t| Type::union(&t));
                (CKind::List(parts), ty)
            }
            ExprKind::Pipe(head, stages) => {
                let (head, ty) = self.expr(items, head, frames)?;
                let (stages, ty) = self.stages(items, stages, ty, frames)?;
                (CKind::Pipe(Box::new(head), stages), ty)
            }
            ExprKind::Input => (CKind::Input, None),
            ExprKind::Read(path) => {
                let (path, _) = self.expr(items, path, frames)?;
                (CKind::Read(Box::new(path)), None)
            }
        };
        let span = expr.span;
        Ok((CExpr { kind, span }, ty))
    }

    fn exprs(
        &mut self,
        items: &[Item],
        exprs: &[Expr],
        frames: &mut Frames,
    ) -> Result<(Vec<CExpr>, Option<Vec<Type>>), Diagnostic> {
        let mut out = Vec::new();
        let mut types = Some(Vec::new());
        for e in exprs {
            let (e, ty) = self.expr(items, e, frames)?;
            out.push(e);
            types = types.zip(ty).map(|(mut all, ty)| {
                all.push(ty);
                all
            });
        }
        Ok((out, types))
    }

    fn name(
        &mut self,
        name: &str,
        span: Span,
        frames: &Frames,
    ) -> Result<(CKind, Known), Diagnostic> {
        for (up, matcher) in frames.iter().rev().enumerate() {
            if name == "it" {
                let ty = Type::of_regex(&matcher.regex);
                return Ok((CKind::Capture { up, group: 0 }, ty));
            }
            let group = matcher.re.capture_names().position(|n| n == Some(name));
            if let Some(group) = group {
                let ty = Type::of_capture(&matcher.regex, name);
                return Ok((CKind::Capture { up, group }, ty));
            }
        }
        if let Some(&id) = self.scope.globals.get(name) {
            return Ok((
                CKind::Global(id, name.to_string()),
                self.global_types[id].clone(),
            ));
        }
        let d = self.error(span, format!("`{name}` isn't defined"));
        Err(if name == "it" {
            d.label("`it` is the matched text, so it only exists inside a rule")
        } else if self.scope.fns.contains_key(name) {
            d.label(format!(
                "`{name}` is a function: use `{name}(…)` or `… | {name}`"
            ))
        } else if self.scope.types.contains_key(name) {
            d.label(format!(
                "`{name}` is a type: capture a string of it with `:x({name})`, then use `x`"
            ))
        } else if frames.is_empty() {
            d.label("no `let` defines this")
        } else {
            d.label(format!(
                "the pattern doesn't capture this with `:{name}(…)`"
            ))
        })
    }

    fn function(&self, name: &Name) -> Result<usize, Diagnostic> {
        self.scope.fns.get(&name.text).copied().ok_or_else(|| {
            self.error(
                name.span,
                format!("There is no function called `{}`", name.text),
            )
        })
    }

    // ---- stages ----

    fn stages<'a>(
        &mut self,
        items: &[Item],
        stages: &[Stage],
        mut ty: Known,
        frames: &mut Frames<'a>,
    ) -> Result<(Vec<CStage>, Known), Diagnostic> {
        let mut out = Vec::new();
        for stage in stages {
            let (kind, next) = self.stage(items, stage, ty, frames)?;
            let span = stage.span;
            out.push(CStage { kind, span });
            ty = next;
        }
        Ok((out, ty))
    }

    fn stage<'a>(
        &mut self,
        items: &[Item],
        stage: &Stage,
        ty: Known,
        frames: &mut Frames<'a>,
    ) -> Result<(CStageKind, Known), Diagnostic> {
        Ok(match &stage.kind {
            StageKind::Call(name) => {
                let id = self.function(name)?;
                let ty = self.check_call(id, name.span, &ty)?;
                (CStageKind::Call(id), ty)
            }
            StageKind::Rules(strategy, rules) => {
                let rules = rules
                    .iter()
                    .map(|rule| self.rule(items, *strategy, rule, frames))
                    .collect::<Result<_, _>>()?;
                (CStageKind::Rules(*strategy, rules), None)
            }
            StageKind::FixPipe(stages) => {
                let (stages, _) = self.stages(items, stages, None, frames)?;
                (CStageKind::FixPipe(stages), None)
            }
            StageKind::Find(p) => {
                let matcher = self.matcher(items, p, false)?;
                let ty = Type::of_regex(&matcher.regex);
                (CStageKind::Find(matcher), ty)
            }
            StageKind::Split(p) => (CStageKind::Split(self.matcher(items, p, false)?), None),
            StageKind::Keep(p) => {
                let matcher = self.matcher(items, p, true)?;
                let ty = Type::of_regex(&matcher.regex);
                (
                    CStageKind::Filter {
                        matcher,
                        keep: true,
                    },
                    ty,
                )
            }
            StageKind::Drop(p) => {
                let matcher = self.matcher(items, p, true)?;
                (
                    CStageKind::Filter {
                        matcher,
                        keep: false,
                    },
                    ty,
                )
            }
            StageKind::Is(p) => (
                CStageKind::Is(self.matcher(items, p, true)?),
                Type::of_regex("true|false"),
            ),
            StageKind::As(p) => {
                let checked = self.checked(items, p)?;
                let ty = checked.ty.clone();
                (CStageKind::As(checked), ty)
            }
            StageKind::Join(e) => (CStageKind::Join(self.expr(items, e, frames)?.0), None),
            StageKind::Print => (CStageKind::Print, ty),
            StageKind::Write(e) | StageKind::Append(e) => {
                let append = matches!(stage.kind, StageKind::Append(_));
                let path = self.expr(items, e, frames)?.0;
                (CStageKind::Write { path, append }, ty)
            }
        })
    }

    fn rule(
        &mut self,
        items: &[Item],
        strategy: Strategy,
        rule: &Rule,
        frames: &Frames,
    ) -> Result<CRule, Diagnostic> {
        let matcher = self.matcher(items, &rule.pattern, strategy == Strategy::Match)?;
        let mut inner = frames.clone();
        inner.push(&matcher);
        let (replacement, _) = self.expr(items, &rule.replacement, &mut inner)?;
        Ok(CRule {
            matcher,
            replacement,
            text: rule.pattern.text.clone(),
            span: rule.span,
        })
    }
}

fn expr_acts(e: &CExpr, effects: &[bool]) -> bool {
    match &e.kind {
        CKind::Str(_) | CKind::Capture { .. } | CKind::Global(..) | CKind::Input => false,
        CKind::Call(id, arg) => effects[*id] || expr_acts(arg, effects),
        CKind::Concat(es) | CKind::List(es) => es.iter().any(|e| expr_acts(e, effects)),
        CKind::Pipe(head, stages) => {
            expr_acts(head, effects) || stages.iter().any(|s| stage_acts(s, effects))
        }
        CKind::Read(path) => expr_acts(path, effects),
    }
}

fn stage_acts(stage: &CStage, effects: &[bool]) -> bool {
    match &stage.kind {
        CStageKind::Print | CStageKind::Write { .. } => true,
        CStageKind::Call(id) => effects[*id],
        CStageKind::Rules(_, rules) => rules.iter().any(|r| expr_acts(&r.replacement, effects)),
        CStageKind::FixPipe(stages) => stages.iter().any(|s| stage_acts(s, effects)),
        CStageKind::Join(e) => expr_acts(e, effects),
        _ => false,
    }
}
