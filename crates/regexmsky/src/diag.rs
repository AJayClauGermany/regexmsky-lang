//! Errors and warnings, and how they are shown.

use crate::ast::Span;
use ariadne::{Color, Config, IndexType, Label, Report, ReportKind, Source as Text};

/// Which source text a span points into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Prelude,
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug)]
pub struct Diagnostic {
    pub severity: Severity,
    pub origin: Origin,
    pub span: Span,
    pub message: String,
    /// Shown next to the highlighted code.
    pub label: Option<String>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn error(origin: Origin, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Error,
            origin,
            span,
            message: message.into(),
            label: None,
            help: None,
        }
    }

    pub fn warning(origin: Origin, span: Span, message: impl Into<String>) -> Self {
        Diagnostic {
            severity: Severity::Warning,
            ..Self::error(origin, span, message)
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Render as human-readable text with the offending code underlined.
    pub fn render(&self, file: &str, source: &str, color: bool) -> String {
        let (file, source) = match self.origin {
            Origin::Prelude => ("prelude", crate::PRELUDE),
            Origin::User => (file, source),
        };
        let end = self.span.end.min(source.len());
        let range = self.span.start.min(end)..end;
        let (kind, tint) = match self.severity {
            Severity::Error => (ReportKind::Error, Color::Red),
            Severity::Warning => (ReportKind::Warning, Color::Yellow),
        };
        let config = Config::default()
            .with_color(color)
            .with_index_type(IndexType::Byte);
        let mut report = Report::build(kind, (file, range.clone()))
            .with_config(config)
            .with_message(&self.message)
            .with_label(
                Label::new((file, range))
                    .with_message(self.label.as_deref().unwrap_or("here"))
                    .with_color(tint),
            );
        if let Some(help) = &self.help {
            report = report.with_help(help);
        }
        let mut out = Vec::new();
        report
            .finish()
            .write((file, Text::from(source)), &mut out)
            .expect("writing to a Vec cannot fail");
        String::from_utf8_lossy(&out).into_owned()
    }
}

/// Quote a string for a message, shortening it if it is long.
pub fn quote(s: &str) -> String {
    const MAX: usize = 60;
    if s.chars().count() > MAX {
        let head: String = s.chars().take(MAX).collect();
        format!("{head:?}… ({} characters)", s.chars().count())
    } else {
        format!("{s:?}")
    }
}
