use std::io::IsTerminal;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::source::{SourceMap, Span};

pub mod color {
    use super::*;

    #[derive(Copy, Clone, Debug, PartialEq, Eq)]
    pub enum ColorMode {
        Auto,
        Always,
        Never,
    }

    static COLOR_MODE: AtomicU8 = AtomicU8::new(0);

    pub fn set_color_mode(mode: ColorMode) {
        let v = match mode {
            ColorMode::Auto => 0,
            ColorMode::Always => 1,
            ColorMode::Never => 2,
        };
        COLOR_MODE.store(v, Ordering::Relaxed);
    }

    pub fn get_color_mode() -> ColorMode {
        match COLOR_MODE.load(Ordering::Relaxed) {
            1 => ColorMode::Always,
            2 => ColorMode::Never,
            _ => ColorMode::Auto,
        }
    }

    pub fn enabled_for_stderr() -> bool {
        match get_color_mode() {
            ColorMode::Always => true,
            ColorMode::Never => false,
            ColorMode::Auto => {
                std::env::var_os("NO_COLOR").is_none() && std::io::stderr().is_terminal()
            }
        }
    }

    pub fn enabled_for_stdout() -> bool {
        match get_color_mode() {
            ColorMode::Always => true,
            ColorMode::Never => false,
            ColorMode::Auto => {
                std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
            }
        }
    }

    pub fn paint(text: &str, code: &str, enabled: bool) -> String {
        if enabled {
            format!("\x1b[{}m{}\x1b[0m", code, text)
        } else {
            text.to_owned()
        }
    }

    pub fn bold(text: &str, enabled: bool) -> String {
        paint(text, "1", enabled)
    }

    pub fn bold_red(text: &str, enabled: bool) -> String {
        paint(text, "1;31", enabled)
    }

    pub fn bold_green(text: &str, enabled: bool) -> String {
        paint(text, "1;32", enabled)
    }

    pub fn bold_yellow(text: &str, enabled: bool) -> String {
        paint(text, "1;33", enabled)
    }

    pub fn bold_blue(text: &str, enabled: bool) -> String {
        paint(text, "1;34", enabled)
    }

    pub fn bold_cyan(text: &str, enabled: bool) -> String {
        paint(text, "1;36", enabled)
    }
}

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
        self.render_with_color(sources, color::enabled_for_stderr())
    }

    pub fn render_with_color(&self, sources: &SourceMap, use_color: bool) -> String {
        let mut out = String::new();
        let (sev_text, sev_code) = match self.severity {
            Severity::Error => ("error", "1;31"),
            Severity::Warning => ("warning", "1;33"),
        };
        let header_left =
            color::paint(&format!("{}[{}]", sev_text, self.code), sev_code, use_color);
        let header_msg = color::bold(&self.message, use_color);
        out.push_str(&format!("{}: {}\n", header_left, header_msg));

        self.render_label(&self.primary, sources, '^', true, use_color, &mut out);
        for note in &self.notes {
            self.render_label(note, sources, '-', false, use_color, &mut out);
        }
        if let Some(help) = &self.help {
            let eq = color::bold_blue("=", use_color);
            let h_lbl = color::bold("help:", use_color);
            out.push_str(&format!("   {} {} {}\n", eq, h_lbl, help));
        }
        out
    }

    fn render_label(
        &self,
        label: &Label,
        sources: &SourceMap,
        marker: char,
        is_primary: bool,
        use_color: bool,
        out: &mut String,
    ) {
        let file = sources.get(label.span.file);
        let (line, col) = file.line_col(label.span.start);
        let line_str = file.line_text(line);
        let line_num = line.to_string();
        let gutter = " ".repeat(line_num.len());

        let arrow = color::bold_blue("-->", use_color);
        let pipe = color::bold_blue("|", use_color);
        let lnum_c = color::bold_blue(&line_num, use_color);

        out.push_str(&format!("  {} {}:{}:{}\n", arrow, file.name, line, col));
        out.push_str(&format!("   {} {}\n", gutter, pipe));
        out.push_str(&format!("   {} {} {}\n", lnum_c, pipe, line_str));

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
        let marker_code = if is_primary {
            match self.severity {
                Severity::Error => "1;31",
                Severity::Warning => "1;33",
            }
        } else {
            "1;34"
        };
        if label.message.is_empty() {
            let carets_c = color::paint(&carets, marker_code, use_color);
            out.push_str(&format!("   {} {} {}{}\n", gutter, pipe, spaces, carets_c));
        } else {
            let carets_msg_c = color::paint(
                &format!("{} {}", carets, label.message),
                marker_code,
                use_color,
            );
            out.push_str(&format!(
                "   {} {} {}{}\n",
                gutter, pipe, spaces, carets_msg_c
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

        let colored = diag.render_with_color(&sm, true);
        assert!(colored.contains("\x1b[1;31merror[E0384]\x1b[0m"));
        assert!(colored.contains("\x1b[1;34m-->\x1b[0m"));
    }
}
