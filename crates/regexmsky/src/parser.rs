//! Text to syntax tree, with chumsky.
//!
//! The parser is scannerless. Patterns are embedded Pomsky, which has its own lexical rules, so a
//! pattern is only *delimited* here (respecting quotes, comments and brackets) and its text is
//! handed to the Pomsky compiler later.

use crate::ast::*;
use crate::diag::{Diagnostic, Origin};
use chumsky::error::{RichPattern, RichReason};
use chumsky::prelude::*;

type Extra<'a> = extra::Err<Rich<'a, char>>;

/// Words that cannot name a type, function or variable.
pub const KEYWORDS: &[&str] = &[
    "type", "fn", "let", "match", "once", "each", "fix", "find", "split", "keep", "drop", "is",
    "as", "join", "print", "write", "append", "read", "input", "it",
];

pub fn parse(source: &str, origin: Origin) -> Result<Vec<Item>, Vec<Diagnostic>> {
    program()
        .parse(source)
        .into_result()
        .map_err(|errors| errors.iter().map(|e| to_diagnostic(e, origin)).collect())
}

fn to_diagnostic(error: &Rich<'_, char>, origin: Origin) -> Diagnostic {
    let span = conv(*error.span());
    let expected = match error.reason() {
        RichReason::Custom(message) => return Diagnostic::error(origin, span, message.clone()),
        RichReason::ExpectedFound { expected, .. } => expected,
    };
    // Whitespace is always allowed and never what someone forgot, so only name real alternatives.
    let mut names: Vec<String> = expected
        .iter()
        .filter_map(|p| match p {
            RichPattern::Token(c) if c.is_whitespace() || **c == '#' => None,
            RichPattern::Token(c) => Some(format!("`{}`", **c)),
            RichPattern::Label(l) => Some(l.to_string()),
            RichPattern::Identifier(i) => Some(format!("`{}`", i.trim_matches('"'))),
            RichPattern::EndOfInput => Some("the end of the program".into()),
            _ => None,
        })
        .collect();
    names.sort();
    names.dedup();
    let message = match error.found() {
        Some(c) => format!("Unexpected `{}`", c.escape_debug()),
        None => "The program ends too early".into(),
    };
    let mut diagnostic = Diagnostic::error(origin, span, message);
    if let Some((last, rest)) = names.split_last() {
        diagnostic = diagnostic.label(if rest.is_empty() {
            format!("expected {last}")
        } else {
            format!("expected {} or {last}", rest.join(", "))
        });
    }
    if error.found() == Some(&'=') {
        diagnostic =
            diagnostic.help("rules in a block, and statements, are separated by `;`".to_string());
    }
    diagnostic
}

fn conv(span: SimpleSpan) -> Span {
    Span::new(span.start, span.end)
}

/// Whitespace and `# comments`.
fn blank<'a>() -> impl Parser<'a, &'a str, (), Extra<'a>> + Clone {
    let comment = just('#')
        .then(any().and_is(just('\n').not()).repeated())
        .ignored();
    let space = any()
        .filter(|c: &char| c.is_whitespace())
        .repeated()
        .at_least(1);
    choice((space, comment)).repeated()
}

/// `p` followed by any amount of blank space.
fn lexeme<'a, T>(
    p: impl Parser<'a, &'a str, T, Extra<'a>> + Clone,
) -> impl Parser<'a, &'a str, T, Extra<'a>> + Clone {
    p.then_ignore(blank())
}

fn symbol<'a>(s: &'static str) -> impl Parser<'a, &'a str, (), Extra<'a>> + Clone {
    lexeme(just(s).ignored().labelled(match s {
        "=>" => "`=>`",
        "->" => "`->`",
        "=" => "`=`",
        ";" => "`;`",
        "|" => "`|`",
        "(" => "`(`",
        ")" => "`)`",
        "[" => "`[`",
        "]" => "`]`",
        "{" => "`{`",
        "}" => "`}`",
        _ => "a symbol",
    }))
}

fn keyword<'a>(word: &'static str) -> impl Parser<'a, &'a str, (), Extra<'a>> + Clone {
    lexeme(text::ascii::keyword(word).ignored())
}

fn name<'a>(what: &'static str) -> impl Parser<'a, &'a str, Name, Extra<'a>> + Clone {
    lexeme(
        text::ascii::ident()
            .filter(|s: &&str| !KEYWORDS.contains(s))
            .map_with(|s: &str, e| Name {
                text: s.to_string(),
                span: conv(e.span()),
            })
            .labelled(what),
    )
}

/// The extent of a pattern: everything up to an unnested `=>`, `->`, `=`, `;` or closing bracket.
fn pattern<'a>() -> impl Parser<'a, &'a str, Pattern, Extra<'a>> + Clone {
    let single = just('\'').then(none_of('\'').repeated()).then(just('\''));
    let double = just('"')
        .then(choice((just('\\').then(any()).ignored(), none_of("\\\"").ignored())).repeated())
        .then(just('"'));
    let comment = just('#').then(any().and_is(just('\n').not()).repeated());
    let chunk = recursive(|chunk| {
        let inside = chunk.repeated();
        choice((
            single.ignored(),
            double.ignored(),
            comment.ignored(),
            inside.clone().delimited_by(just('('), just(')')).ignored(),
            inside.clone().delimited_by(just('['), just(']')).ignored(),
            inside.delimited_by(just('{'), just('}')).ignored(),
            none_of("()[]{}'\"#=;/").and_is(just("->").not()).ignored(),
        ))
    });
    let pomsky = chunk
        .repeated()
        .at_least(1)
        .to_slice()
        .map_with(|text: &str, e| {
            let start = conv(e.span()).start;
            let text = text.trim_end();
            Pattern {
                kind: PatternKind::Pomsky,
                text: text.to_string(),
                span: Span::new(start, start + text.len()),
            }
        });
    let regex = choice((just('\\').then(any()).ignored(), none_of("\\/\n").ignored()))
        .repeated()
        .to_slice()
        .map_with(|text: &str, e| Pattern {
            kind: PatternKind::Regex,
            text: text.to_string(),
            span: conv(e.span()),
        })
        .delimited_by(just('/'), just('/'));
    lexeme(choice((regex, pomsky)).labelled("a pattern"))
}

fn parens<'a>(
    expr: impl Parser<'a, &'a str, Expr, Extra<'a>> + Clone,
) -> impl Parser<'a, &'a str, Expr, Extra<'a>> + Clone {
    expr.delimited_by(symbol("("), just(')').labelled("`)`"))
}

fn string<'a>(
    expr: impl Parser<'a, &'a str, Expr, Extra<'a>> + Clone + 'a,
) -> impl Parser<'a, &'a str, ExprKind, Extra<'a>> + Clone {
    let single = none_of('\'')
        .repeated()
        .to_slice()
        .map(|s: &str| ExprKind::Str(s.to_string()))
        .delimited_by(just('\''), just('\''));

    let unicode = text::digits(16)
        .to_slice()
        .try_map(|hex: &str, span| {
            u32::from_str_radix(hex, 16)
                .ok()
                .and_then(char::from_u32)
                .ok_or_else(|| Rich::custom(span, "Not a Unicode code point"))
        })
        .delimited_by(just("u{"), just('}'));
    let escape = just('\\').ignore_then(
        choice((
            just('n').to('\n'),
            just('t').to('\t'),
            just('r').to('\r'),
            one_of("\\\"{}"),
            unicode,
        ))
        .labelled("an escape: \\n \\t \\r \\\\ \\\" \\{ \\} \\u{…}"),
    );
    let text = choice((escape, none_of("\\\"{}")))
        .repeated()
        .at_least(1)
        .collect::<String>()
        .map_with(|s, e| Expr {
            kind: ExprKind::Str(s),
            span: conv(e.span()),
        });
    let hole = expr.delimited_by(just('{').then(blank()), just('}'));
    let double = choice((text, hole))
        .repeated()
        .collect::<Vec<_>>()
        .map(|mut parts| match parts.len() {
            0 => ExprKind::Str(String::new()),
            1 => parts.remove(0).kind,
            _ => ExprKind::Concat(parts),
        })
        .delimited_by(just('"'), just('"'));
    choice((single, double)).labelled("a string")
}

fn program<'a>() -> impl Parser<'a, &'a str, Vec<Item>, Extra<'a>> {
    let mut expr = Recursive::declare();
    let mut stages = Recursive::declare();

    let atom = choice((
        string(expr.clone()),
        just('(')
            .then(blank())
            .ignore_then(expr.clone())
            .then_ignore(just(')').labelled("`)`"))
            .map(|e: Expr| e.kind),
        expr.clone()
            .separated_by(symbol(","))
            .allow_trailing()
            .collect()
            .delimited_by(symbol("["), just(']').labelled("`]`"))
            .map(ExprKind::List),
        text::ascii::keyword("input").to(ExprKind::Input),
        text::ascii::keyword("it").to(ExprKind::Name("it".into())),
        text::ascii::keyword("read")
            .then(blank())
            .ignore_then(parens(expr.clone()))
            .map(|e| ExprKind::Read(Box::new(e))),
        text::ascii::ident()
            .filter(|s: &&str| !KEYWORDS.contains(s))
            .map_with(|s: &str, e| Name {
                text: s.to_string(),
                span: conv(e.span()),
            })
            .labelled("a name")
            // No space before the parenthesis: `f(x)` is a call, `f (x)` a concatenation.
            .then(parens(expr.clone()).or_not())
            .map(|(name, arg)| match arg {
                Some(arg) => ExprKind::Call(name, Box::new(arg)),
                None => ExprKind::Name(name.text),
            }),
    ))
    .map_with(|kind, e| Expr {
        kind,
        span: conv(e.span()),
    });

    let concat = lexeme(atom)
        .repeated()
        .at_least(1)
        .collect::<Vec<Expr>>()
        .map(|mut parts| {
            if parts.len() == 1 {
                return parts.remove(0);
            }
            let span = Span::new(parts[0].span.start, parts[parts.len() - 1].span.end);
            Expr {
                kind: ExprKind::Concat(parts),
                span,
            }
        });

    expr.define(
        concat
            .then(symbol("|").ignore_then(stages.clone()).or_not())
            .map(|(head, stages): (Expr, Option<Vec<Stage>>)| match stages {
                None => head,
                Some(stages) => Expr {
                    span: Span::new(head.span.start, stages[stages.len() - 1].span.end),
                    kind: ExprKind::Pipe(Box::new(head), stages),
                },
            }),
    );

    let rule = pattern().then_ignore(symbol("=>")).then(expr.clone()).map(
        |(pattern, replacement): (Pattern, Expr)| Rule {
            span: Span::new(pattern.span.start, replacement.span.end),
            pattern,
            replacement,
        },
    );
    let rules = rule
        .separated_by(symbol(";"))
        .allow_trailing()
        .collect::<Vec<_>>()
        .delimited_by(symbol("{"), just('}').labelled("`}`"));

    let block = |word, strategy| {
        keyword(word)
            .ignore_then(rules.clone())
            .map(move |rules| StageKind::Rules(strategy, rules))
    };
    let with_pattern = |word, make: fn(Pattern) -> StageKind| {
        keyword(word)
            .ignore_then(pattern().delimited_by(symbol("("), just(')').labelled("`)`")))
            .map(make)
    };
    let with_expr = |word, make: fn(Expr) -> StageKind| {
        keyword(word).ignore_then(parens(expr.clone())).map(make)
    };
    let stage = choice((
        block("match", Strategy::Match),
        block("once", Strategy::Once),
        block("each", Strategy::Each),
        keyword("fix").ignore_then(choice((
            rules
                .clone()
                .map(|rules| StageKind::Rules(Strategy::Fix, rules)),
            stages
                .clone()
                .delimited_by(symbol("("), just(')').labelled("`)`"))
                .map(StageKind::FixPipe),
        ))),
        with_pattern("find", StageKind::Find),
        with_pattern("split", StageKind::Split),
        with_pattern("keep", StageKind::Keep),
        with_pattern("drop", StageKind::Drop),
        with_pattern("is", StageKind::Is),
        with_pattern("as", StageKind::As),
        with_expr("join", StageKind::Join),
        with_expr("write", StageKind::Write),
        with_expr("append", StageKind::Append),
        text::ascii::keyword("print").to(StageKind::Print),
        text::ascii::ident()
            .filter(|s: &&str| !KEYWORDS.contains(s))
            .map_with(|s: &str, e| {
                StageKind::Call(Name {
                    text: s.to_string(),
                    span: conv(e.span()),
                })
            })
            .labelled("a function name"),
    ))
    .map_with(|kind, e| Stage {
        kind,
        span: conv(e.span()),
    });
    stages.define(
        lexeme(stage)
            .separated_by(symbol("|"))
            .at_least(1)
            .collect::<Vec<_>>(),
    );

    let item = choice((
        keyword("type")
            .ignore_then(name("a type name"))
            .then_ignore(symbol("="))
            .then(pattern())
            .then_ignore(symbol(";"))
            .map(|(name, pattern)| Item::Type { name, pattern }),
        keyword("fn")
            .ignore_then(name("a function name"))
            .then(
                symbol(":")
                    .ignore_then(pattern())
                    .then_ignore(symbol("->"))
                    .then(pattern())
                    .or_not(),
            )
            .then_ignore(symbol("="))
            .then(stages)
            .then_ignore(symbol(";").or_not())
            .map(|((name, sig), body)| Item::Fn { name, sig, body }),
        keyword("let")
            .ignore_then(name("a name"))
            .then_ignore(symbol("="))
            .then(expr.clone())
            .then_ignore(symbol(";"))
            .map(|(name, value)| Item::Let { name, value }),
        expr.then_ignore(symbol(";")).map(Item::Expr),
    ));

    blank()
        .ignore_then(item.repeated().collect())
        .then_ignore(end())
}
