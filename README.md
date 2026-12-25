# regexmsky

An experimental language to find out how far string rewriting can go.

- **Every value is a string**, or a list of them.
- **Every type is a regex.** It says which strings belong to it.
- **Every function is a rewrite.** It's made of rules that replace what a pattern matches.

```
type Word = [w]+;

# Rules are `pattern => replacement`. Patterns are written in Pomsky.
fn swap = once { :a(Word) ' ' :b(Word) => b ' ' a };

['hello world', 'one two'] | swap | print;     # world hello, two one
```

## Adding two numbers

There is no arithmetic in the interpreter. This is addition, for numbers of any size:

```
478+956
|4+9|7+5|8+6                                     line up the digits
|IIIIIIIIIIIII|IIIIIIIIIIII|IIIIIIIIIIIIII       write them as tallies; dropping the + adds them
|I|IIII|III|IIII                                 '|IIIIIIIIII' => 'I|'   ten here are one to the left
1434                                             turn the tallies back into digits
```

[`examples/addition.rxm`](examples/addition.rxm) has the whole program, next to two other ways to do
it. Subtraction, multiplication, comparison and sums are built the same way in the
[prelude](crates/regexmsky/src/prelude.rxm).

## Try it

In the browser, with every rewrite shown step by step:

```bash
node web/build.mjs && python3 -m http.server -d dist
```

On the command line:

```bash
cargo run --release -p regexmsky-cli -- examples/addition.rxm
```

```bash
echo "3 4 5" | cargo run --release -p regexmsky-cli -- --trace -e "input | words | sum | print"
```

Building the playground needs Node, the `wasm32-unknown-unknown` target, and the `wasm-bindgen` CLI
in the version that `Cargo.lock` has. `node web/build.mjs --single` also makes
`dist/playground.html`, the whole playground in one file.

## What's here

| | |
|---|---|
| [`docs/language.md`](docs/language.md) | The language: a guide and reference |
| [`docs/design.md`](docs/design.md) | Why it is the way it is, what it borrows, and open questions |
| [`examples/`](examples) | Example programs, also in the playground |
| [`crates/regexmsky`](crates/regexmsky) | The language itself: parser, type checker and interpreter |
| [`crates/regexmsky-cli`](crates/regexmsky-cli) | The `regexmsky` command |
| [`crates/regexmsky-wasm`](crates/regexmsky-wasm), [`web/`](web) | The playground |

It's built on [chumsky](https://codeberg.org/zesterer/chumsky) (parsing),
[pomsky](https://github.com/pomsky-lang/pomsky) (the pattern language) and
[fancy-regex](https://docs.rs/fancy-regex) (matching).

## Publishing the playground

Every push to `main` deploys it to GitHub Pages, once *Settings → Pages → Source* is set to
*GitHub Actions*.
