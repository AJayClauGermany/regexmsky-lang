# The language

A program is a series of statements, each ending in `;`. Comments start with `#`.

```
'hello' | upper | print;
```

## Strings

| | |
|---|---|
| `'text'` | Exactly this text. There are no escapes. |
| `"a\tb"` | Text with escapes: `\n` `\t` `\r` `\\` `\"` `\{` `\}` `\u{e9}` |
| `"hi {name}"` | Text with the value of any expression in it |
| `'a' x 'b'` | Written side by side, strings are joined |

There are no numbers or booleans, only strings that look like them: `'42'`, `'true'`.

## Lists

`['a', 'b']` is a list. A single string is the same as a list of one, and lists don't nest.

Everything works on each string of a list, so nothing like `map` is needed:

```
['ada', 'grace'] | upper | print;      # ADA, GRACE
['ada', 'grace'] '!'                   # ['ada!', 'grace!']
['a', 'b'] ['1', '2']                  # ['a1', 'b2']
```

Joining lists of different lengths is an error, unless one of them has a single string. Joining
anything to the empty list `[]` gives `[]`.

`join` is the only thing that sees a list as a whole.

## Pipelines

`x | f | g` passes `x` through `f`, then `g`. `f(x)` is the same as `x | f`, for functions that have a
name. A function takes one value. To give it more, join them into one string: `add(a '+' b)`.

## Patterns

Patterns are written in [Pomsky](https://pomsky-lang.org/docs/), which compiles to regexes but is
easier to read. Text is quoted, spaces mean nothing, and types can be used by name.

| | |
|---|---|
| `'text'` | This text |
| `.` `C` | Any character but a newline, any character at all |
| `[w]` `[d]` `[s]` `[n]` | A word character, digit, space, newline |
| `['a'-'z' '_']` `[!s]` | One of these, anything but these |
| `*` `+` `?` `{2,3}` | Repeat; add `lazy` to match as little as possible |
| `a b` `a \| b` `( … )` | One after the other, either, grouping |
| `:x( … )` | Capture as `x` |
| `::x` | The text that `x` captured, again |
| `Start` `End` `%` | The start of the string, its end, a word boundary |
| `>> …` `<< …` `!>> …` `!<< …` | If followed by, preceded by, not followed by, not preceded by |
| `range '0'-'255'` | A number in this range |
| `recursion` | This whole pattern again, for nesting such as brackets |
| `Num` | A type |

`/…/` is a plain regex, in which `(?&Num)` stands for a type and `(?P<x>…)` captures.

## Rules

A rule is `pattern => replacement`. In the replacement, `x` is what `:x(…)` captured, or nothing if
it took no part in the match, and `it` is the whole match. The replacement can be any expression,
including a pipeline with more rules in it, which also see the captures from outside.

A block of rules says how they are applied:

| | |
|---|---|
| `once { … }` | Take the first rule that matches anywhere. Rewrite its leftmost match. |
| `each { … }` | Rewrite every match in one pass from left to right. Where rules compete, the leftmost match wins, then the first rule. |
| `fix { … }` | Do what `once` does until nothing changes. |
| `match { … }` | Take the first rule that matches the *whole* string. |
| `fix( … )` | Repeat a pipeline until nothing changes: `fix(each { … } \| f)` |

A string that no rule matches stays as it is.

In `each`, all rules see the original string, so this swaps `a` and `b`:

```
'abba' | each { 'a' => 'b'; 'b' => 'a' } | print;      # baab
```

A replacement can be a list. The string then becomes several strings, or none:

```
'1x2' | once { 'x' => ['a', 'b'] } | print;            # 1a2, 1b2
['keep', 'lose'] | match { 'lose' => [] } | print;     # keep
```

## Types and definitions

```
type Hex = [d 'a'-'f']+;
fn shout = upper | match { Any => it '!' };
let name = 'ada';
```

A **type** is a pattern with a name. It can use other types, but can't capture or refer to itself.

A **function** is a pipeline with a name. Functions can call themselves and each other, in any order.
The `;` after one is optional. A signature says what it takes and returns:

```
fn add : Num '+' Num -> Num = …;
```

Every string that goes in or comes out must match, as a whole. That's checked twice:

- **Before running**, as far as the types are known. Types are compared as sets of strings. If no
  string could fit, it's an error. If some might not, it's a warning with an example:

  ```
  Warning: `inc` might not accept this
   1 │ input | find(Digit*) | inc | print;
     │                        ─┬─
     │                         ╰─── here it could be given ""
  ```

- **While running**, for every string.

What's known before running is the type of quoted strings, captures, joined strings, lists, `find`,
`keep`, `as`, and functions with a signature. Results of rules aren't. A pattern with lookaround,
word boundaries or `::x` doesn't describe a regular set of strings, so it's only checked while
running.

A **name** set by `let` can't be changed.

## Stages

These go in a pipeline, as functions do. `find` and `split` look for matches inside each string. The
others compare whole strings.

| | |
|---|---|
| `find(P)` | A list of every match |
| `split(P)` | A list of what is between the matches |
| `keep(P)` `drop(P)` | Only the strings that match, only those that don't |
| `is(P)` | `'true'` or `'false'` |
| `as(P)` | The same strings, or an error if one doesn't match |
| `join(x)` | One string, with `x` between |
| `print` | Show each string on a line, and pass the value on |
| `write(path)` `append(path)` | Put each string on a line of a file, and pass the value on |

## Input

`input` is all of standard input as one string. `read(path)` is the text of a file.

## Built-in functions

They are written in the language, in the [prelude](../crates/regexmsky/src/prelude.rxm). A program
can define any of these names again, which doesn't affect the other built-in functions.

| | |
|---|---|
| Types | `Any` `Digit` `Num` `Int` `Bool` `Lower` `Upper` `Letter` `Word` |
| Text | `lines` `words` `chars` `trim` `upper` `lower` `reverse` |
| Arithmetic | `add('1+2')` `sub('1-2')` `mul('2*3')` `inc` `dec` `compare('1 2')` |
| Tallies | `unary('3')` is `III`, `decimal('III')` is `3` |
| Booleans | `not` `and('true false')` `or('true false')` |
| Lists | `sum` `count` |

`upper` and `lower` only know the letters a to z. Arithmetic is on whole numbers from 0; only the
result of `sub` and `dec` can be negative.

## Limits

A program stops with an error if it goes through too much text (about 4 million rewrites of short
strings; `--no-limit` turns this off), makes a string of over 64 MB, or nests calls too deeply (some
hundreds in the browser, thousands on the command line).
