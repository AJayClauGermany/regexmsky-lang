//! Regexes as types: deciding whether every string of one regex also belongs to another.
//!
//! Regular languages are closed under intersection and complement, so "is `A` a subtype of `B`?" is
//! decidable. Both regexes become DFAs, which are then walked in lockstep: a reachable pair of states
//! where only `A` accepts is a string that `A` has and `B` lacks. The walk is breadth-first, so the
//! string found is a shortest one, which makes it a good example for an error message.
//!
//! Lookaround and backreferences are not regular. A regex that uses them has no static type and is
//! only checked while the program runs.

use regex_automata::dfa::{Automaton, StartKind, dense};
use regex_automata::util::{primitives::StateID, start};
use regex_automata::{Anchored, MatchKind};
use regex_syntax::hir::{Hir, HirKind};
use std::collections::{HashMap, VecDeque};

/// Give up on a type whose regex is longer than this: the check is an aid, and must stay fast.
const MAX_REGEX: usize = 16 * 1024;
const MAX_DFA_BYTES: usize = 4 * 1024 * 1024;
const MAX_PAIRS: usize = 50_000;

type Dfa = dense::DFA<Vec<u32>>;

/// One state of each of the two automata being compared.
type Pair = (StateID, StateID);

/// The strings an expression can produce, as a regex without captures or assertions.
#[derive(Clone, Debug, PartialEq)]
pub struct Type(String);

#[derive(Debug, PartialEq)]
pub enum Relation {
    /// Every string of the first type is in the second.
    Subtype,
    /// Some are and some are not; here is one that is not.
    Overlap { outside: String },
    /// None are; here is one.
    Disjoint { example: String },
}

impl Type {
    pub fn literal(s: &str) -> Type {
        Type(regex_syntax::escape(s))
    }

    /// The type of a string that matches all of `regex`.
    pub fn of_regex(regex: &str) -> Option<Type> {
        Self::of_hir(&parse(regex)?)
    }

    /// The type of what the group called `name` captures in `regex`.
    pub fn of_capture(regex: &str, name: &str) -> Option<Type> {
        let hir = parse(regex)?;
        let (inner, optional) = find_capture(&hir, name, false)?;
        let ty = Self::of_hir(inner)?;
        // A group that took no part in the match is the empty string.
        Some(if optional {
            Type(format!("(?:{})?", ty.0))
        } else {
            ty
        })
    }

    pub fn concat(parts: &[Type]) -> Option<Type> {
        Self::limited(parts.iter().map(|t| format!("(?:{})", t.0)).collect())
    }

    pub fn union(parts: &[Type]) -> Option<Type> {
        let parts: Vec<_> = parts.iter().map(|t| format!("(?:{})", t.0)).collect();
        (!parts.is_empty()).then(|| Self::limited(parts.join("|")))?
    }

    fn of_hir(hir: &Hir) -> Option<Type> {
        // What an assertion means depends on the text around it, which a type does not have.
        if !hir.properties().look_set().is_empty() {
            return None;
        }
        Self::limited(without_captures(hir).to_string())
    }

    fn limited(regex: String) -> Option<Type> {
        (regex.len() <= MAX_REGEX).then_some(Type(regex))
    }

    /// How this type relates to `other`, or `None` if that takes too much work to find out.
    pub fn relation(&self, other: &Type) -> Option<Relation> {
        let (a, b) = (self.dfa()?, other.dfa()?);
        let from = start::Config::new().anchored(Anchored::Yes);
        let first = (a.start_state(&from).ok()?, b.start_state(&from).ok()?);
        let accepts = |dfa: &Dfa, state| dfa.is_match_state(dfa.next_eoi_state(state));

        let bytes = distinct_bytes(&a, &b);
        let mut came_from: HashMap<Pair, Option<(Pair, u8)>> = HashMap::from([(first, None)]);
        let mut queue = VecDeque::from([first]);
        let mut shared = false;
        let mut outside = None;
        while let Some(pair) = queue.pop_front() {
            if accepts(&a, pair.0) {
                if accepts(&b, pair.1) {
                    shared = true;
                } else if outside.is_none() {
                    outside = Some(pair);
                }
                if shared && outside.is_some() {
                    break;
                }
            }
            for &byte in &bytes {
                let next = (a.next_state(pair.0, byte), b.next_state(pair.1, byte));
                if a.is_dead_state(next.0) || came_from.contains_key(&next) {
                    continue;
                }
                if came_from.len() >= MAX_PAIRS {
                    return None;
                }
                came_from.insert(next, Some((pair, byte)));
                queue.push_back(next);
            }
        }
        let Some(mut pair) = outside else {
            return Some(Relation::Subtype);
        };
        let mut witness = Vec::new();
        while let Some((previous, byte)) = came_from[&pair] {
            witness.push(byte);
            pair = previous;
        }
        witness.reverse();
        let witness = String::from_utf8_lossy(&witness).into_owned();
        Some(if shared {
            Relation::Overlap { outside: witness }
        } else {
            Relation::Disjoint { example: witness }
        })
    }

    fn dfa(&self) -> Option<Dfa> {
        let config = dense::Config::new()
            .start_kind(StartKind::Anchored)
            .match_kind(MatchKind::All)
            .dfa_size_limit(Some(MAX_DFA_BYTES))
            .determinize_size_limit(Some(MAX_DFA_BYTES));
        dense::Builder::new()
            .configure(config)
            .build(&format!(r"\A(?:{})\z", self.0))
            .ok()
    }
}

/// One byte for each way the two automata can tell bytes apart, the most readable one first.
fn distinct_bytes(a: &Dfa, b: &Dfa) -> Vec<u8> {
    let (a, b) = (a.byte_classes(), b.byte_classes());
    let readable = (b'a'..=b'z').chain(b'0'..=b'9').chain(b' '..=b'~');
    let mut seen = std::collections::HashSet::new();
    readable
        .chain(0..=255)
        .filter(|&byte| seen.insert((a.get(byte), b.get(byte))))
        .collect()
}

fn parse(regex: &str) -> Option<Hir> {
    (regex.len() <= MAX_REGEX)
        .then(|| regex_syntax::parse(regex).ok())
        .flatten()
}

fn find_capture<'h>(hir: &'h Hir, name: &str, optional: bool) -> Option<(&'h Hir, bool)> {
    match hir.kind() {
        HirKind::Capture(c) if c.name.as_deref() == Some(name) => Some((&c.sub, optional)),
        HirKind::Capture(c) => find_capture(&c.sub, name, optional),
        HirKind::Repetition(r) => find_capture(&r.sub, name, optional || r.min == 0),
        HirKind::Concat(subs) => subs.iter().find_map(|h| find_capture(h, name, optional)),
        HirKind::Alternation(subs) => subs.iter().find_map(|h| find_capture(h, name, true)),
        _ => None,
    }
}

fn without_captures(hir: &Hir) -> Hir {
    match hir.kind() {
        HirKind::Capture(c) => without_captures(&c.sub),
        HirKind::Repetition(r) => {
            let mut r = r.clone();
            r.sub = Box::new(without_captures(&r.sub));
            Hir::repetition(r)
        }
        HirKind::Concat(subs) => Hir::concat(subs.iter().map(without_captures).collect()),
        HirKind::Alternation(subs) => Hir::alternation(subs.iter().map(without_captures).collect()),
        _ => hir.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn relation(a: &str, b: &str) -> Relation {
        let ty = |r| Type::of_regex(r).unwrap();
        ty(a).relation(&ty(b)).unwrap()
    }

    #[test]
    fn inclusion() {
        assert_eq!(relation("[0-9]+", "[0-9]*"), Relation::Subtype);
        assert_eq!(relation("a|ab", "ab?"), Relation::Subtype);
        assert_eq!(relation("(aa)+", "a+"), Relation::Subtype);
        assert_eq!(relation(r"é+", r"\w+"), Relation::Subtype);
    }

    #[test]
    fn witnesses_are_shortest() {
        let outside = |s: &str| Relation::Overlap { outside: s.into() };
        assert_eq!(relation("[0-9]*", "[0-9]+"), outside(""));
        assert_eq!(relation("a+", "(aa)+"), outside("a"));
        assert_eq!(relation("(?s).*", "[a-z]*"), outside("0"));
        assert_eq!(
            relation("[0-9]+", "[a-z]+"),
            Relation::Disjoint {
                example: "0".into()
            }
        );
    }

    #[test]
    fn captures() {
        let ty = |name| Type::of_capture("(?P<a>[0-9]+)(?:,(?P<b>x))?", name).unwrap();
        assert_eq!(
            ty("a").relation(&Type::of_regex("[0-9]+").unwrap()),
            Some(Relation::Subtype)
        );
        assert_eq!(
            ty("b").relation(&Type::literal("x")),
            Some(Relation::Overlap {
                outside: String::new()
            })
        );
    }

    #[test]
    fn assertions_have_no_static_type() {
        assert_eq!(Type::of_regex(r"\bfoo"), None);
        assert_eq!(Type::of_regex(r"(a)\1"), None);
    }
}
