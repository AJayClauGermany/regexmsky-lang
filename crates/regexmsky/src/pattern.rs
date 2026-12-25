//! Compiling patterns: Pomsky or `/regex/` text, plus the named types in scope, to a matcher.

use crate::ast::{Pattern, PatternKind, Span};
use crate::diag::{Diagnostic, Origin};
use fancy_regex::Regex;
use pomsky::options::{CompileOptions, RegexFlavor};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Names with a meaning in Pomsky, which a type can therefore not have.
pub const POMSKY_NAMES: &[&str] = &[
    "C",
    "Codepoint",
    "G",
    "Grapheme",
    "Start",
    "End",
    "U",
    "atomic",
    "base",
    "call",
    "else",
    "enable",
    "disable",
    "greedy",
    "if",
    "lazy",
    "range",
    "recursion",
    "regex",
    "reluctant",
    "test",
    "unicode",
];

/// A named regex. Types never contain capture groups, so using one never binds a name.
#[derive(Debug)]
pub struct TypeDef {
    pub name: String,
    /// The compiled regex.
    pub regex: String,
    /// A self-contained Pomsky expression: whatever it refers to is defined inside it. That keeps a
    /// type's meaning fixed even where one of the names it uses has been redefined.
    pub pomsky: String,
}

/// A regex that is searched for inside a string.
#[derive(Debug)]
pub struct Matcher {
    pub re: Regex,
    /// The regex without any anchoring that was added.
    pub regex: String,
}

/// Looks up a type by name.
pub type Lookup<'a> = dyn FnMut(&str, Span) -> Result<Option<Rc<TypeDef>>, Diagnostic> + 'a;

/// Compile a pattern to regex syntax.
fn to_regex(
    pattern: &Pattern,
    origin: Origin,
    lookup: &mut Lookup,
) -> Result<(String, Vec<Rc<TypeDef>>), Diagnostic> {
    match pattern.kind {
        PatternKind::Pomsky => {
            let types = referenced_types(&pattern.text, pattern.span, lookup)?;
            let regex = compile_pomsky(pattern, &types, origin)?;
            Ok((regex, types))
        }
        PatternKind::Regex => Ok((expand_regex(pattern, origin, lookup)?, Vec::new())),
    }
}

/// Compile a pattern into a matcher. `whole` makes it match only entire strings.
pub fn compile(
    pattern: &Pattern,
    whole: bool,
    origin: Origin,
    lookup: &mut Lookup,
) -> Result<Matcher, Diagnostic> {
    let (regex, _) = to_regex(pattern, origin, lookup)?;
    matcher(regex, whole)
        .map_err(|e| Diagnostic::error(origin, pattern.span, "This regex isn't supported").label(e))
}

/// Compile the right-hand side of `type name = …;`.
pub fn compile_type(
    name: &str,
    pattern: &Pattern,
    origin: Origin,
    lookup: &mut Lookup,
) -> Result<TypeDef, Diagnostic> {
    let (regex, types) = to_regex(pattern, origin, lookup)?;
    let compiled = matcher(regex.clone(), false).map_err(|e| {
        Diagnostic::error(origin, pattern.span, "This regex isn't supported").label(e)
    })?;
    if compiled.re.captures_len() > 1 {
        return Err(Diagnostic::error(
            origin,
            pattern.span,
            format!("Type `{name}` contains a capture group"),
        )
        .label("types only describe strings; they can't bind names")
        .help("capture where the type is used instead, for example `:x(T)`"));
    }
    let pomsky = match pattern.kind {
        // The newlines end a comment, if the text finishes with one.
        PatternKind::Pomsky => format!("({}{}\n)", declarations(&types), pattern.text),
        PatternKind::Regex => format!(
            "(regex \"{}\")",
            regex.replace('\\', "\\\\").replace('"', "\\\"")
        ),
    };
    Ok(TypeDef {
        name: name.to_string(),
        regex,
        pomsky,
    })
}

fn matcher(regex: String, whole: bool) -> Result<Matcher, String> {
    let source = if !whole {
        regex.clone()
    } else if regex.contains(r"\g<0>") {
        // Recursion must re-enter the pattern itself and not the anchors around it.
        format!(
            r"\A(?P<__whole>{})\z",
            regex.replace(r"\g<0>", r"\g<__whole>")
        )
    } else {
        format!(r"\A(?:{regex})\z")
    };
    let re = Regex::new(&source).map_err(|e| e.to_string())?;
    Ok(Matcher { re, regex })
}

fn declarations(types: &[Rc<TypeDef>]) -> String {
    types
        .iter()
        .map(|t| format!("let {} = {};\n", t.name, t.pomsky))
        .collect()
}

fn compile_pomsky(
    pattern: &Pattern,
    types: &[Rc<TypeDef>],
    origin: Origin,
) -> Result<String, Diagnostic> {
    let prefix = declarations(types);
    let source = format!("{prefix}{}", pattern.text);
    let compile = |flavor| {
        let options = CompileOptions {
            flavor,
            ..Default::default()
        };
        let (regex, diagnostics, _) = pomsky::Expr::parse_and_compile(&source, options);
        (regex, diagnostics)
    };
    // The Rust flavour is an exact fit for the engine. The PCRE one adds lookaround, backreferences
    // and recursion, which the engine also has.
    let (Some(regex), _) = compile(RegexFlavor::Rust) else {
        let (regex, diagnostics) = compile(RegexFlavor::Pcre);
        return match regex {
            Some(regex) => Ok(fix_pcre_escapes(&regex)),
            None => Err(pomsky_error(pattern, prefix.len(), diagnostics, origin)),
        };
    };
    Ok(regex)
}

fn pomsky_error(
    pattern: &Pattern,
    offset: usize,
    diagnostics: Vec<pomsky::diagnose::Diagnostic>,
    origin: Origin,
) -> Diagnostic {
    let Some(first) = diagnostics
        .into_iter()
        .find(|d| d.severity == pomsky::diagnose::Severity::Error)
    else {
        return Diagnostic::error(origin, pattern.span, "Invalid pattern");
    };
    let span = first
        .span
        .range()
        .filter(|r| r.start >= offset)
        .map(|r| {
            let at = pattern.span.start;
            Span::new(r.start - offset + at, r.end - offset + at)
        })
        .unwrap_or(pattern.span);
    let mut diagnostic = Diagnostic::error(origin, span, first.msg.to_string());
    if let Some(help) = first.help {
        diagnostic = diagnostic.help(help.to_string());
    }
    diagnostic
}

/// `\h` is horizontal space in PCRE but a hex digit in fancy-regex.
fn fix_pcre_escapes(regex: &str) -> String {
    let mut out = String::with_capacity(regex.len());
    let mut chars = regex.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('h') => out.push_str(r"[\p{Zs}\t]"),
            Some('H') => out.push_str(r"[^\p{Zs}\t]"),
            Some(c) => {
                out.push('\\');
                out.push(c);
            }
            None => out.push('\\'),
        }
    }
    out
}

/// The types that a Pomsky expression mentions, ignoring strings, comments and capture names.
fn referenced_types(
    text: &str,
    span: Span,
    lookup: &mut Lookup,
) -> Result<Vec<Rc<TypeDef>>, Diagnostic> {
    let mut seen = BTreeSet::new();
    let mut types = Vec::new();
    let mut chars = text.char_indices().peekable();
    let mut previous = ' ';
    while let Some((start, c)) = chars.next() {
        match c {
            '\'' => while chars.next().is_some_and(|(_, c)| c != '\'') {},
            '"' => {
                while let Some((_, c)) = chars.next() {
                    match c {
                        '\\' => drop(chars.next()),
                        '"' => break,
                        _ => {}
                    }
                }
            }
            '#' => while chars.next().is_some_and(|(_, c)| c != '\n') {},
            '[' => {
                // Character classes only name Pomsky's own classes, but may quote a bracket.
                let mut quote = None;
                for (_, c) in chars.by_ref() {
                    match (quote, c) {
                        (Some(q), c) if q == c => quote = None,
                        (None, '\'' | '"') => quote = Some(c),
                        (None, ']') => break,
                        _ => {}
                    }
                }
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut end = start + c.len_utf8();
                while let Some(&(i, c)) = chars.peek() {
                    if !(c.is_ascii_alphanumeric() || c == '_') {
                        break;
                    }
                    end = i + c.len_utf8();
                    chars.next();
                }
                let word = &text[start..end];
                if previous != ':' && !POMSKY_NAMES.contains(&word) && seen.insert(word) {
                    let at = Span::new(span.start + start, span.start + end);
                    types.extend(lookup(word, at)?);
                }
            }
            _ => {}
        }
        previous = c;
    }
    Ok(types)
}

/// Replace every `(?&Name)` in a plain regex by the type it names.
fn expand_regex(
    pattern: &Pattern,
    origin: Origin,
    lookup: &mut Lookup,
) -> Result<String, Diagnostic> {
    let text = &pattern.text;
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    let mut i = 0;
    while i < text.len() {
        let tail = &text[i..];
        if let Some(escaped) = tail.strip_prefix('\\') {
            i += 1 + escaped.chars().next().map_or(0, char::len_utf8);
        } else if let Some(name) = tail.strip_prefix("(?&") {
            let name = &name[..name.find(')').unwrap_or(name.len())];
            let at = pattern.span.start + i + 3;
            let span = Span::new(at, at + name.len());
            let ty = lookup(name, span)?.ok_or_else(|| {
                Diagnostic::error(origin, span, format!("There is no type called `{name}`"))
            })?;
            out.push_str(&text[rest..i]);
            out.push_str("(?:");
            out.push_str(&ty.regex);
            out.push(')');
            i = (i + 3 + name.len() + 1).min(text.len());
            rest = i;
        } else {
            i += tail.chars().next().map_or(1, char::len_utf8);
        }
    }
    out.push_str(&text[rest..]);
    Ok(out)
}
