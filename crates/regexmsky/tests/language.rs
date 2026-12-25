//! Programs, and what they print.

use regexmsky::{Diagnostic, Memory, Options, Severity, compile};

fn run_with(source: &str, mut host: Memory) -> Result<Memory, Diagnostic> {
    let (program, _) = compile(source).map_err(|mut e| e.remove(0))?;
    program.run(&mut host, Options::default()).1?;
    Ok(host)
}

fn output(source: &str) -> String {
    match run_with(source, Memory::default()) {
        Ok(host) => host.output,
        Err(d) => panic!("{}", d.render("test", source, false)),
    }
}

fn error(source: &str) -> String {
    match run_with(source, Memory::default()) {
        Ok(host) => panic!("should have failed, but printed {:?}", host.output),
        Err(d) => d.message,
    }
}

fn warnings(source: &str) -> Vec<Diagnostic> {
    let (_, warnings) = compile(source).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(warnings.iter().all(|d| d.severity == Severity::Warning));
    warnings
}

/// Check what one expression's strings are, one on each line.
#[track_caller]
fn check(expr: &str, expected: &[&str]) {
    let lines: String = expected.iter().map(|s| format!("{s}\n")).collect();
    assert_eq!(output(&format!("{expr} | print;")), lines, "{expr}");
}

#[test]
fn strings() {
    check(r"'a' 'b'", &["ab"]);
    check(r"'\n{x}'", &[r"\n{x}"]);
    check(r#""a\tb\{\}\u{e9}""#, &["a\tb{}é"]);
    check(r#""<{'x' | upper}{"y"}>""#, &["<Xy>"]);
    check("('a' 'b') # comment\n 'c'", &["abc"]);
}

#[test]
fn lists_work_elementwise() {
    check("['a', 'b'] '!'", &["a!", "b!"]);
    check("['a', 'b'] ['1', '2']", &["a1", "b2"]);
    check("[['a'], [], ['b', 'c'],]", &["a", "b", "c"]);
    check("['ab', 'cb'] | once { 'b' => 'x' }", &["ax", "cx"]);
    check("[] 'a'", &[]);
    assert_eq!(
        error("['a', 'b'] ['1', '2', '3'] | print;"),
        "These lists have different lengths"
    );
}

#[test]
fn strategies() {
    check("'aabb' | once { 'b' => 'x'; 'a' => 'y' }", &["aaxb"]);
    check("'aabb' | each { 'b' => 'x'; 'a' => 'y' }", &["yyxx"]);
    check("'aabb' | match { 'a' => 'x' }", &["aabb"]);
    check("'aabb' | match { ['ab']+ => 'x' }", &["x"]);
    check("'aabb' | fix { 'ab' => '' }", &[""]);
    check(
        "'abc' | fix(once { 'a' => 'b' } | once { 'bb' => 'c' })",
        &["cc"],
    );
    // A rule that reproduces its input has reached a fixpoint, not an endless loop.
    check("'a' | fix { 'a' => 'a' }", &["a"]);
}

#[test]
fn each_is_one_simultaneous_pass() {
    check("'ab' | each { 'a' => 'b'; 'b' => 'a' }", &["ba"]);
    // The leftmost match wins, then the first rule.
    check("'abc' | each { 'bc' => '1'; 'ab' => '2' }", &["2c"]);
    check("'abc' | each { 'a' => '1'; 'ab' => '2' }", &["1bc"]);
    // Lookbehind sees the text before the match, even if it was just rewritten.
    check("'aaa' | each { (<< 'a') 'a' => 'b' }", &["abb"]);
}

#[test]
fn empty_matches() {
    check("'héy' | each { '' => '-' }", &["-h-é-y-"]);
    check("'baac' | each { 'a'* => '-' }", &["-b-c-"]);
    check("'' | each { '' => 'x' }", &["x"]);
    check("'héy' | split('')", &["h", "é", "y"]);
    check("'' | split(',')", &[""]);
    check("',a,,b' | split(',')", &["", "a", "", "b"]);
}

#[test]
fn a_rule_can_make_several_strings_or_none() {
    check("'1x2' | once { 'x' => ['a', 'b'] }", &["1a2", "1b2"]);
    check("['keep', 'lose'] | match { 'lose' => [] }", &["keep"]);
    check(
        "'xy' | fix { 'x' => ['1', '2']; 'y' => ['3', '4'] }",
        &["13", "14", "23", "24"],
    );
}

#[test]
fn captures() {
    check(
        "'k=v' | once { :k(Word) '=' :v(Word) => v '=' k }",
        &["v=k"],
    );
    check("'a' | once { 'a' :b('b')? => '<' b '>' }", &["<>"]);
    check("'abc' | each { ['ab'] => it it }", &["aabbc"]);
    check("'xx y' | once { :a([w]) ::a => a }", &["x y"]);
    // Inner rules see the captures of the rules around them.
    check(
        "'a-b' | match { :l(C) '-' :r(C) => 'LR' | each { 'L' => l it; 'R' => r it } }",
        &["aLbR"],
    );
    check("'ab' | match { 'ab' => 'x' | match { 'x' => it } }", &["x"]);
}

#[test]
fn patterns() {
    check(r"'a1b22' | find(/[0-9]+/)", &["1", "22"]);
    check(r"'a1b22' | find(/[a-z](?&Num)/)", &["a1", "b22"]);
    check(r"'a/b' | split(/\//)", &["a", "b"]);
    check(
        r"'k: v' | once { /(?P<k>\w+): (?P<v>\w+)/ => v k }",
        &["vk"],
    );
    check("'7 77 300' | words | keep(range '0'-'255')", &["7", "77"]);
    check(
        "'f(a(b)c)' | find('(' (![ '()'] | recursion)* ')')",
        &["(a(b)c)"],
    );
    check(
        "['(())', '(()'] | is('(' recursion* ')')",
        &["true", "false"],
    );
    // A space is not a hex digit, which is what `\\h` means to the regex engine.
    check("'a b' | each { [h] (>> 'b') => '_' }", &["a_b"]);
    check("'a;=>b' | once { ';' '=>' => '-' }", &["a-b"]);
}

#[test]
fn list_stages() {
    check("['a', 'b', 'c'] | join(', ')", &["a, b, c"]);
    check("[] | join(',')", &[""]);
    check("['1', 'x', '2'] | keep(Num)", &["1", "2"]);
    check("['1', 'x', '2'] | drop(Num)", &["x"]);
    check("['1', 'x'] | is(Num)", &["true", "false"]);
    check("'1' | as(Num)", &["1"]);
    assert_eq!(
        error("input 'x' | as(Num) | print;"),
        "\"x\" has the wrong type"
    );
}

#[test]
fn definitions() {
    // In any order, and a function can call itself.
    check(
        "fn f = g | upper; fn g = each { 'a' => 'b' } 'a' | f",
        &["B"],
    );
    check(
        "fn f = match { 'x' :r('x'*) => f(r) '.' } 'xxx' | f",
        &["..."],
    );
    check("type A = B B; type B = 'x' | 'y'; 'xy' | is(A)", &["true"]);
    check("let a = 'x'; fn f = match { Any => it a } 'y' | f", &["yx"]);
}

#[test]
fn a_program_can_replace_the_prelude_but_not_break_it() {
    // `Num` in the prelude is built from its own `Digit`, and `sum` calls its own `add`.
    check("type Digit = 'x'; '12' | is(Num)", &["true"]);
    check("type Digit = 'x'; 'x1' | is(Digit Num)", &["true"]);
    check("fn add = match { Any => 'no' } ['1', '2'] | sum", &["3"]);
    check("fn add = match { Any => 'no' } '1+2' | add", &["no"]);
}

#[test]
fn files_and_input() {
    let mut host = Memory {
        input: "b\na\n".into(),
        ..Memory::default()
    };
    host.files.insert("in".into(), "one\r\ntwo\n".into());
    let host = run_with(
        "input | print; input | lines | join('+') | print;
         read('in') | lines | write('out'); read('in') | write('copy');
         'x' | write('log'); 'y' | append('log'); read(['out', 'log']) | join('') | print;",
        host,
    )
    .unwrap();
    assert_eq!(host.output, "b\na\nb+a\none\ntwo\nx\ny\n");
    assert_eq!(host.files["out"], "one\ntwo\n");
    assert_eq!(host.files["copy"], "one\r\ntwo\n");
    assert_eq!(error("read('nope') | print;"), "Couldn't read \"nope\"");
}

#[test]
fn prelude_text() {
    check("' a  b\n' | trim", &["a  b"]);
    check("' a  b\n' | words", &["a", "b"]);
    check("\"a\\n\\nb\\n\" | lines", &["a", "", "b"]);
    check("'Hello, Wörld' | upper", &["HELLO, WöRLD"]);
    check("'Hello' | lower", &["hello"]);
    check("['', 'añb'] | reverse", &["", "bña"]);
    check("'true' | not", &["false"]);
    check("['true true', 'true false'] | and", &["true", "false"]);
    check("['false false', 'true false'] | or", &["false", "true"]);
}

#[test]
fn prelude_arithmetic() {
    check("['007+3', '0+0', '99+1'] | add", &["10", "0", "100"]);
    check(
        "['5-7', '100-1', '7-7', '3-1000'] | sub",
        &["-2", "99", "0", "-997"],
    );
    check("['9'] | inc", &["10"]);
    check("['0', '10'] | dec", &["-1", "9"]);
    check(
        "['0', '9', '10', '12'] | unary | decimal",
        &["0", "9", "10", "12"],
    );
    check("[] | sum", &["0"]);
    check("['1', '2', '3', '4', '5'] | sum", &["15"]);
    check("[] | count", &["0"]);
    check("['', '', 'x'] | count", &["3"]);
    check("['3 12', '12 3', '4 04'] | compare", &["<", ">", "="]);
}

/// Compare the prelude's arithmetic with the machine's.
#[test]
fn arithmetic_agrees_with_the_machine() {
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // Vary the number of digits as well.
        i128::from((seed >> 8) >> (seed % 50))
    };
    let pairs: Vec<(i128, i128)> = (0..60).map(|_| (random(), random())).collect();
    let run = |op: &str, f: fn(i128, i128) -> i128| {
        let args: Vec<_> = pairs.iter().map(|(a, b)| format!("'{a}{op}{b}'")).collect();
        let name = match op {
            "+" => "add",
            "-" => "sub",
            _ => "mul",
        };
        let expected: Vec<_> = pairs.iter().map(|&(a, b)| f(a, b).to_string()).collect();
        let expected: Vec<_> = expected.iter().map(String::as_str).collect();
        check(&format!("[{}] | {name}", args.join(",")), &expected);
    };
    run("+", |a, b| a + b);
    run("-", |a, b| a - b);
    run("*", |a, b| a * b);
}

#[test]
fn types_are_checked_before_running() {
    let never = "`add` can never accept this";
    assert_eq!(error("'one' | add | print;"), never);
    assert_eq!(error("add('1' '2') | print;"), never);
    assert_eq!(
        error("'x' | once { :a(Letter) => add(a '+' a) } | print;"),
        never
    );
    // Even in a function that is never called.
    assert_eq!(error("fn f = match { :w('x'+) => add(w) }"), never);
    assert_eq!(
        error("fn f : Num -> Num = find(Letter);"),
        "`f` never returns what it promises"
    );

    assert!(warnings("'a1' | find(Num) | inc | print;").is_empty());
    assert!(warnings("input | match { :a(Num) :b(Num) => add(a '+' b) } | print;").is_empty());
    let [warning] = &warnings("input | find(Digit*) | inc | print;")[..] else {
        panic!("expected one warning")
    };
    assert_eq!(warning.message, "`inc` might not accept this");
    assert_eq!(
        warning.label.as_deref(),
        Some("here it could be given \"\"")
    );
}

#[test]
fn types_are_checked_while_running() {
    assert_eq!(error("input 'x' | inc | print;"), "`inc` can't take \"x\"");
    assert_eq!(
        error("fn f : Any -> Num = each { 'a' => 'b' } 'a' | f | print;"),
        "`f` broke its promise: it returned \"b\""
    );
}

#[test]
fn mistakes_are_explained() {
    assert_eq!(
        error("'a' | nope | print;"),
        "There is no function called `nope`"
    );
    assert_eq!(error("nope | print;"), "`nope` isn't defined");
    assert_eq!(
        error("'a' | find(Nope) | print;"),
        "Variable `Nope` doesn't exist"
    );
    assert_eq!(
        error("type T = T 'x';"),
        "Type `T` is defined in terms of itself"
    );
    assert_eq!(
        error("type T = :x('x');"),
        "Type `T` contains a capture group"
    );
    assert_eq!(
        error("type T = 'x'; type T = 'y';"),
        "The type `T` is defined twice"
    );
    assert_eq!(
        error("x | print; let x = 'a';"),
        "`x` is used before its definition"
    );
    assert_eq!(
        error("'a' | once { 'a' => 'b' 'c' => 'd' } | print;"),
        "Unexpected `=`"
    );
    assert_eq!(error("'a' | print"), "The program ends too early");
    assert_eq!(
        warnings("'a' | upper;")[0].message,
        "This result is never used"
    );
    assert!(warnings("fn show = upper | print; 'a' | show;").is_empty());
}

#[test]
fn pattern_errors_point_at_the_pattern() {
    let source = "type A = 'é'; 'x' | once { A [nope] => '' } | print;";
    let error = compile(source).err().unwrap().remove(0);
    assert_eq!(&source[error.span.start..error.span.end], "nope");
}

#[test]
fn runaway_programs_stop() {
    assert!(error("'a' | fix { 'a' => 'ab' } | print;").starts_with("Gave up"));
    assert!(error("'a' | fix { 'a' => 'b'; 'b' => 'a' } | print;").starts_with("Gave up"));
    assert!(error("'a' | fix(each { 'a' => 'aa' }) | print;").starts_with("Gave up"));
    let doubling = "'aaaaaaaa' | fix { :a('a'+) => a a } | print;";
    assert_eq!(error(doubling), "The string grew too large");
}

#[test]
fn deep_recursion_stops() {
    let endless = "fn f = match { :a(Any) => f(a 'x') } 'a' | f | print;";
    assert_eq!(error(endless), "Too many nested calls");
}

#[test]
fn the_trace_shows_each_rewrite() {
    let source = "fn f = each { 'a' => 'x' } 'banana' | f | print;";
    let (program, _) = compile(source).unwrap();
    let options = Options {
        trace: 10,
        ..Options::default()
    };
    let (trace, _) = program.run(&mut Memory::default(), options);
    let [event] = &trace[..] else {
        panic!("{trace:?}")
    };
    assert_eq!(event.function.as_deref(), Some("f"));
    assert_eq!(event.spans, [1..2, 3..4, 5..6]);
    assert_eq!(&*event.after[0], "bxnxnx");
}
