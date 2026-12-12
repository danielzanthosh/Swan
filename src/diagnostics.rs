use crate::source::{SourceMap, Span};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Label {
    pub span: Span,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub primary: Label,
    pub notes: Vec<Label>,
    pub help: Option<String>,
}

impl Diagnostic {
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            severity: Severity::Error,
            code,
            message: message.into(),
            primary: Label {
                span,
                message: String::new(),
            },
            notes: Vec::new(),
            help: None,
        }
    }

    pub fn with_label(mut self, message: impl Into<String>) -> Self {
        self.primary.message = message.into();
        self
    }

    pub fn with_note(mut self, span: Span, message: impl Into<String>) -> Self {
        self.notes.push(Label {
            span,
            message: message.into(),
        });
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    /// Formats a human-readable diagnostic with source snippet and caret underline.
    pub fn render(&self, sources: &SourceMap) -> String {
        let mut out = String::new();
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        out.push_str(&format!("{}[{}]: {}\n", sev, self.code, self.message));

        self.render_label(&self.primary, sources, '^', &mut out);
        for note in &self.notes {
            self.render_label(note, sources, '-', &mut out);
        }
        if let Some(help) = &self.help {
            out.push_str(&format!("   = help: {}\n", help));
        }
        out
    }

    fn render_label(&self, label: &Label, sources: &SourceMap, marker: char, out: &mut String) {
        let file = sources.get(label.span.file);
        let (line, col) = file.line_col(label.span.start);
        let line_str = file.line_text(line);
        let line_num = line.to_string();
        let gutter = " ".repeat(line_num.len());

        out.push_str(&format!("  --> {}:{}:{}\n", file.name, line, col));
        out.push_str(&format!("   {} |\n", gutter));
        out.push_str(&format!("   {} | {}\n", line_num, line_str));

        let prefix_chars = col.saturating_sub(1);
        let span_bytes = label.span.end.saturating_sub(label.span.start) as usize;
        let span_chars = if span_bytes == 0 {
            1
        } else {
            let s = (label.span.start as usize).min(file.source.len());
            let e = (label.span.end as usize).min(file.source.len());
            file.source[s..e]
                .split('\n')
                .next()
                .map(|part| part.chars().count().max(1))
                .unwrap_or(1)
        };

        let spaces = " ".repeat(prefix_chars);
        let carets = marker.to_string().repeat(span_chars);
        if label.message.is_empty() {
            out.push_str(&format!("   {} | {}{}\n", gutter, spaces, carets));
        } else {
            out.push_str(&format!(
                "   {} | {}{} {}\n",
                gutter, spaces, carets, label.message
            ));
        }
    }
}

#[derive(Debug, Default)]
pub struct DiagnosticBag {
    items: Vec<Diagnostic>,
}

impl DiagnosticBag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, diag: Diagnostic) {
        self.items.push(diag);
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn items(&self) -> &[Diagnostic] {
        &self.items
    }

    pub fn render_all(&self, sources: &SourceMap) -> String {
        self.items
            .iter()
            .map(|d| d.render(sources))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_diagnostic_includes_caret_and_help() {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("main.swan", "x := 10\nx = 20");
        let diag = Diagnostic::error(
            "E0384",
            "cannot assign twice to immutable variable `x`",
            Span::new(fid, 8, 9),
        )
        .with_label("cannot assign")
        .with_note(Span::new(fid, 0, 1), "first binding here")
        .with_help("consider making this binding mutable: `mut x`");
        let rendered = diag.render(&sm);
        assert!(rendered.contains("error[E0384]"));
        assert!(rendered.contains("main.swan:2:1"));
        assert!(rendered.contains("^ cannot assign"));
        assert!(rendered.contains("help: consider making this binding mutable"));
    }
}
