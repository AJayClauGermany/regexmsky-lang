# Design notes

What the language borrows, the choices behind it, and what is still open.

## Where the ideas come from

| Idea | From | Here |
|---|---|---|
| Ordered rules, run until none applies | [Markov algorithms](https://en.wikipedia.org/wiki/Markov_algorithm), [Thue](https://esolangs.org/wiki/Thue) | `fix { … }` |
| Programs as stages of regex replacement, with loops | [Retina](https://github.com/m-ender/retina) | Pipelines, but with names, types and recursion |
| Rules kept apart from the strategy that applies them | Term rewriting languages such as Stratego | `once`, `each`, `fix`, `match` around the same kind of rule |
| Rules that match the same thing twice | Non-linear patterns in term rewriting | `:x( … ) ::x` |
| Regexes that take text apart instead of finding lines | Rob Pike's [structural regular expressions](https://en.wikipedia.org/wiki/Sam_(text_editor)) | `find`, `split`, `keep`, `drop`, for sam's `x`, `y`, `g`, `v` |
| Regexes as the types of strings | [Boomerang](https://repository.upenn.edu/entities/publication/4ac8804d-ed5e-402d-95ce-da363b1c0cdb) and its lenses | `type`, and signatures |
| Operations that spread over arrays | APL and its descendants | Every operation on a list |

## Choices

**Both sides of a rule read alike.** Pomsky writes "one after the other" by putting things side by
side, so expressions do too: `:a(Num) '+' :b(Num) => b '+' a`.

**Functions take one string.** Several arguments are one string with structure, such as `'1+2'`, and
the signature `Num '+' Num` is the parser for it. The alternative is parameter lists, which would be a
second way to take things apart next to patterns.

**No rule matching is not an error.** The string is then in normal form, as in term rewriting.
Mistakes are what types are for.

**Type checking is set inclusion.** Regular languages are closed under intersection and complement,
so whether every string of one type belongs to another can be decided. Both regexes become DFAs, which
are walked in lockstep; a state that only the first one accepts gives a shortest counterexample. This
makes `Digit+` a subtype of `Digit*` without anyone declaring it. It's in
[`types.rs`](../crates/regexmsky/src/types.rs).

**Folding is joining.** There is no `reduce`. `join('+')` turns a list into an expression, and
rewriting evaluates it. `sum` is written like that, and adds neighbours in parallel passes.

**The interpreter doesn't help.** `upper` could be one line of Rust, and `add` could too. They are
rules in the prelude because the point is to see whether that works.

## The engine

Patterns go from Pomsky to a regex, run by `fancy-regex`. It hands anything regular to the same
automata as the `regex` crate, which take linear time, and only backtracks for lookaround,
backreferences and recursion. `regex` alone lacks those three, and they turn out to matter: sorting,
halving and matching brackets all use them. `regex-lite` would make a smaller download, but has
neither those features nor Unicode classes.

## Open questions

- **Checking the results of rules.** `match` returns one of its replacements, or the string itself if
  none matched, so its type could be worked out as a union. For `each` over a regular type, the result
  is regular as well (it's a finite transducer), so that is possible too. `fix` is Turing-complete, so
  there it isn't.
- **Values in patterns.** `keep(x)` can't use the value of `x`, since patterns are compiled ahead of
  time. Joining the value to the string and using `::x` works, but is awkward.
- **Repeated captures.** `(:x(Digit) ',')+` only keeps the last `x`. It could keep all of them, as a
  list.
- **Running rules backwards.** A lens is a rewrite that can be undone. `:a(Num) '-' :b(Num) => b '-' a`
  has an obvious inverse; for which rules can it be derived?
- **Speed.** `fix` searches the string from the start for every step and copies it for every change.
  Starting where the last change was would help most programs.
- **Markers can clash with the text.** The prelude marks positions with characters such as `;` where
  the types rule them out, and with a private-use character in `reverse`, where nothing does.
