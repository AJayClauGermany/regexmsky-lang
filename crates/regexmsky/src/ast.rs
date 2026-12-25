//! The syntax tree, exactly as written: no names are resolved and no patterns compiled yet.

/// A byte range in one source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }
}

#[derive(Clone, Debug)]
pub struct Name {
    pub text: String,
    pub span: Span,
}

/// The unparsed text of a pattern. `span` covers exactly `text`, so that offsets in errors from the
/// pattern compilers can be mapped back onto the program.
#[derive(Clone, Debug)]
pub struct Pattern {
    pub kind: PatternKind,
    pub text: String,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatternKind {
    /// The default: a [Pomsky](https://pomsky-lang.org) expression.
    Pomsky,
    /// `/…/`: a plain regex.
    Regex,
}

#[derive(Clone, Debug)]
pub enum Item {
    Type {
        name: Name,
        pattern: Pattern,
    },
    Fn {
        name: Name,
        sig: Option<(Pattern, Pattern)>,
        body: Vec<Stage>,
    },
    Let {
        name: Name,
        value: Expr,
    },
    Expr(Expr),
}

#[derive(Clone, Debug)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum ExprKind {
    Str(String),
    Name(String),
    Call(Name, Box<Expr>),
    /// Juxtaposition, and also interpolated strings.
    Concat(Vec<Expr>),
    List(Vec<Expr>),
    Pipe(Box<Expr>, Vec<Stage>),
    Input,
    Read(Box<Expr>),
}

#[derive(Clone, Debug)]
pub struct Stage {
    pub kind: StageKind,
    pub span: Span,
}

#[derive(Clone, Debug)]
pub enum StageKind {
    Call(Name),
    Rules(Strategy, Vec<Rule>),
    /// `fix( … )`: run a pipeline until its value stops changing.
    FixPipe(Vec<Stage>),
    Find(Pattern),
    Split(Pattern),
    Keep(Pattern),
    Drop(Pattern),
    Is(Pattern),
    As(Pattern),
    Join(Expr),
    Print,
    Write(Expr),
    Append(Expr),
}

/// How a block of rules is applied to a string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Strategy {
    /// The first rule that matches the *whole* string.
    Match,
    /// The first rule that matches anywhere, at its leftmost match, one time.
    Once,
    /// One left-to-right pass that rewrites every match.
    Each,
    /// `Once`, repeated until no rule applies.
    Fix,
}

impl Strategy {
    pub fn keyword(self) -> &'static str {
        match self {
            Strategy::Match => "match",
            Strategy::Once => "once",
            Strategy::Each => "each",
            Strategy::Fix => "fix",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Rule {
    pub pattern: Pattern,
    pub replacement: Expr,
    pub span: Span,
}
