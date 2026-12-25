//! regexmsky: a language where every value is a string, every type is a regex and every function
//! rewrites strings.
//!
//! ```
//! use regexmsky::{Memory, Options, compile};
//!
//! let (program, _warnings) = compile("'2+3' | add | print;").unwrap();
//! let mut host = Memory::default();
//! program.run(&mut host, Options::default()).1.unwrap();
//! assert_eq!(host.output, "5\n");
//! ```

mod ast;
mod compile;
mod diag;
mod eval;
mod parser;
mod pattern;
mod types;

pub use ast::{Span, Strategy};
pub use compile::Program;
pub use diag::{Diagnostic, Origin, Severity};
pub use eval::{Host, Options, TraceEvent};
pub use parser::KEYWORDS;

use std::collections::BTreeMap;

/// Definitions that every program can use, themselves written in the language.
pub const PRELUDE: &str = include_str!("prelude.rxm");

/// Compile a program. Gives warnings along with it, or everything that is wrong.
pub fn compile(source: &str) -> Result<(Program, Vec<Diagnostic>), Vec<Diagnostic>> {
    let mut compiler = compile::Compiler::new();
    compiler.module(&parser::parse(PRELUDE, Origin::Prelude)?, Origin::Prelude);
    compiler.module(&parser::parse(source, Origin::User)?, Origin::User);
    compiler.finish()
}

impl Program {
    /// Run the program. The trace covers everything up to the error, if there is one.
    pub fn run(
        &self,
        host: &mut dyn Host,
        options: Options,
    ) -> (Vec<TraceEvent>, Result<(), Diagnostic>) {
        let mut machine = eval::Machine::new(self, host, options);
        let result = machine.run();
        (machine.trace, result)
    }
}

/// A host that keeps everything in memory, for tests and the browser.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    pub input: String,
    pub output: String,
    pub files: BTreeMap<String, String>,
}

impl Host for Memory {
    fn input(&mut self) -> Result<String, String> {
        Ok(self.input.clone())
    }

    fn print(&mut self, text: &str) -> Result<(), String> {
        self.output.push_str(text);
        Ok(())
    }

    fn read(&mut self, path: &str) -> Result<String, String> {
        self.files
            .get(path)
            .cloned()
            .ok_or_else(|| "there is no such file".into())
    }

    fn write(&mut self, path: &str, text: &str, append: bool) -> Result<(), String> {
        let file = self.files.entry(path.to_string()).or_default();
        if !append {
            file.clear();
        }
        file.push_str(text);
        Ok(())
    }
}
