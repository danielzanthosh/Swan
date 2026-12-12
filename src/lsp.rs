use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};

use crate::ast::*;
use crate::diagnostics::{DiagnosticBag, Severity};
use crate::lexer::lex;
use crate::mir::lower_program;
use crate::ownership::check_ownership;
use crate::parser::parse;
use crate::resolve::{DefKind, ResolutionMap, resolve_program};
use crate::source::{FileId, SourceFile, SourceMap, Span, StringInterner};
use crate::typecheck::{TypeCheckResult, typecheck_program};

// ============================================================================
// Minimal Zero-Dependency JSON Parser & Writer
// ============================================================================

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    pub fn obj(pairs: Vec<(&str, Json)>) -> Self {
        Json::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Json::Int(n) => Some(*n),
            _ => None,
        }
    }

    pub fn encode(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }

    fn write_to(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Int(n) => out.push_str(&n.to_string()),
            Json::Str(s) => {
                out.push('"');
                for ch in s.chars() {
                    match ch {
                        '"' => out.push_str("\\\""),
                        '\\' => out.push_str("\\\\"),
                        '\n' => out.push_str("\\n"),
                        '\r' => out.push_str("\\r"),
                        '\t' => out.push_str("\\t"),
                        c if (c as u32) < 0x20 => {
                            out.push_str(&format!("\\u{:04x}", c as u32));
                        }
                        c => out.push(c),
                    }
                }
                out.push('"');
            }
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_to(out);
                }
                out.push(']');
            }
            Json::Object(pairs) => {
                out.push('{');
                for (i, (k, v)) in pairs.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    Json::Str(k.clone()).write_to(out);
                    out.push(':');
                    v.write_to(out);
                }
                out.push('}');
            }
        }
    }
}

pub fn parse_json(input: &str) -> Result<Json, String> {
    let mut p = JsonParser {
        bytes: input.as_bytes(),
        pos: 0,
    };
    p.parse_value()
}

struct JsonParser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self) -> Result<Json, String> {
        self.skip_ws();
        let b = *self
            .bytes
            .get(self.pos)
            .ok_or_else(|| "unexpected EOF in JSON".to_owned())?;
        match b {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(Json::Str),
            b't' if self.bytes[self.pos..].starts_with(b"true") => {
                self.pos += 4;
                Ok(Json::Bool(true))
            }
            b'f' if self.bytes[self.pos..].starts_with(b"false") => {
                self.pos += 5;
                Ok(Json::Bool(false))
            }
            b'n' if self.bytes[self.pos..].starts_with(b"null") => {
                self.pos += 4;
                Ok(Json::Null)
            }
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => Err(format!("unexpected byte `{}` in JSON", other as char)),
        }
    }

    fn parse_object(&mut self) -> Result<Json, String> {
        self.pos += 1; // {
        self.skip_ws();
        let mut pairs = Vec::new();
        if self.bytes.get(self.pos) == Some(&b'}') {
            self.pos += 1;
            return Ok(Json::Object(pairs));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.skip_ws();
            if self.bytes.get(self.pos) != Some(&b':') {
                return Err("expected `:` in JSON object".into());
            }
            self.pos += 1;
            let val = self.parse_value()?;
            pairs.push((key, val));
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&b',') => self.pos += 1,
                Some(&b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(pairs));
                }
                _ => return Err("expected `,` or `}` in JSON object".into()),
            }
        }
    }

    fn parse_array(&mut self) -> Result<Json, String> {
        self.pos += 1; // [
        self.skip_ws();
        let mut items = Vec::new();
        if self.bytes.get(self.pos) == Some(&b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            items.push(self.parse_value()?);
            self.skip_ws();
            match self.bytes.get(self.pos) {
                Some(&b',') => self.pos += 1,
                Some(&b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                _ => return Err("expected `,` or `]` in JSON array".into()),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        if self.bytes.get(self.pos) != Some(&b'"') {
            return Err("expected `\"` in JSON string".into());
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(&b) = self.bytes.get(self.pos) {
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b == b'\\' {
                self.pos += 1;
                let esc = *self
                    .bytes
                    .get(self.pos)
                    .ok_or_else(|| "unterminated escape in JSON string".to_owned())?;
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'b' => out.push('\x08'),
                    b'f' => out.push('\x0c'),
                    b'u' => {
                        let hex = std::str::from_utf8(
                            self.bytes
                                .get(self.pos..self.pos + 4)
                                .ok_or_else(|| "invalid \\u escape".to_owned())?,
                        )
                        .map_err(|_| "invalid utf8".to_owned())?;
                        self.pos += 4;
                        let code = u32::from_str_radix(hex, 16)
                            .map_err(|_| "invalid hex in \\u".to_owned())?;
                        if let Some(ch) = char::from_u32(code) {
                            out.push(ch);
                        }
                    }
                    _ => return Err("unknown escape in JSON string".into()),
                }
            } else {
                let s = std::str::from_utf8(&self.bytes[self.pos..])
                    .map_err(|_| "invalid utf-8 in JSON".to_owned())?;
                let ch = s.chars().next().unwrap();
                out.push(ch);
                self.pos += ch.len_utf8();
            }
        }
        Err("unterminated JSON string".into())
    }

    fn parse_number(&mut self) -> Result<Json, String> {
        let start = self.pos;
        if self.bytes.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while let Some(&b) = self.bytes.get(self.pos) {
            if b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-') {
                self.pos += 1;
            } else {
                break;
            }
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).map_err(|e| e.to_string())?;
        let n = s.parse::<i64>().unwrap_or(0);
        Ok(Json::Int(n))
    }
}

// ============================================================================
// LSP Server State & Handlers
// ============================================================================

struct AnalyzedDoc {
    sources: SourceMap,
    fid: FileId,
    interner: StringInterner,
    diags: DiagnosticBag,
    program: Program,
    resolution: ResolutionMap,
    tc: TypeCheckResult,
}

fn analyze_doc(uri: &str, text: &str) -> AnalyzedDoc {
    let mut sources = SourceMap::new();
    let fid = sources.add_file(uri, text);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();
    let tokens = lex(fid, text, &mut interner, &mut diags);
    let program = parse(&tokens, &mut interner, &mut diags);
    let resolution = resolve_program(&program, &mut interner, &mut diags);
    let tc = typecheck_program(&program, &resolution, &interner, &mut diags);
    if !diags.has_errors() {
        let mir = lower_program(&program, &resolution);
        check_ownership(&mir, &resolution, &tc, &interner, &mut diags);
    }
    AnalyzedDoc {
        sources,
        fid,
        interner,
        diags,
        program,
        resolution,
        tc,
    }
}

fn span_to_lsp_range(file: &SourceFile, span: Span) -> Json {
    let (sl, sc) = file.line_col(span.start);
    let (el, ec) = file.line_col(span.end);
    Json::obj(vec![
        (
            "start",
            Json::obj(vec![
                ("line", Json::Int((sl.saturating_sub(1)) as i64)),
                ("character", Json::Int((sc.saturating_sub(1)) as i64)),
            ]),
        ),
        (
            "end",
            Json::obj(vec![
                ("line", Json::Int((el.saturating_sub(1)) as i64)),
                ("character", Json::Int((ec.saturating_sub(1)) as i64)),
            ]),
        ),
    ])
}

fn lsp_pos_to_offset(file: &SourceFile, line_0: usize, char_0: usize) -> u32 {
    let line_str = file.line_text(line_0 + 1);
    let mut byte_in_line = 0usize;
    for (idx, ch) in line_str.chars().enumerate() {
        if idx >= char_0 {
            break;
        }
        byte_in_line += ch.len_utf8();
    }
    let mut current_line = 0usize;
    let mut line_start = 0usize;
    for (i, b) in file.source.bytes().enumerate() {
        if current_line == line_0 {
            line_start = i;
            break;
        }
        if b == b'\n' {
            current_line += 1;
            line_start = i + 1;
        }
    }
    (line_start + byte_in_line).min(file.source.len()) as u32
}

pub struct LspServer {
    docs: HashMap<String, AnalyzedDoc>,
    shutdown_requested: bool,
}

impl Default for LspServer {
    fn default() -> Self {
        Self::new()
    }
}

impl LspServer {
    pub fn new() -> Self {
        Self {
            docs: HashMap::new(),
            shutdown_requested: false,
        }
    }

    /// Processes a single parsed JSON-RPC message, returning outgoing JSON-RPC messages and `should_exit`.
    pub fn handle_message(&mut self, msg: &Json) -> (Vec<Json>, bool) {
        let mut outgoing = Vec::new();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let id = msg.get("id").cloned();
        let params = msg.get("params");

        match method {
            "initialize" => {
                let result = Json::obj(vec![
                    (
                        "capabilities",
                        Json::obj(vec![
                            ("textDocumentSync", Json::Int(1)), // Full sync
                            ("hoverProvider", Json::Bool(true)),
                            ("definitionProvider", Json::Bool(true)),
                            ("documentSymbolProvider", Json::Bool(true)),
                            (
                                "completionProvider",
                                Json::obj(vec![(
                                    "triggerCharacters",
                                    Json::Array(vec![Json::Str(".".into())]),
                                )]),
                            ),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Json::obj(vec![
                            ("name", Json::Str("swan-lsp".into())),
                            ("version", Json::Str("0.1.0".into())),
                        ]),
                    ),
                ]);
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", result),
                    ]));
                }
            }
            "initialized" => {}
            "shutdown" => {
                self.shutdown_requested = true;
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", Json::Null),
                    ]));
                }
            }
            "exit" => {
                return (outgoing, true);
            }
            "textDocument/didOpen" => {
                if let Some(td) = params.and_then(|p| p.get("textDocument")) {
                    if let (Some(uri), Some(text)) = (
                        td.get("uri").and_then(|u| u.as_str()),
                        td.get("text").and_then(|t| t.as_str()),
                    ) {
                        let doc = analyze_doc(uri, text);
                        outgoing.push(publish_diagnostics_msg(uri, &doc));
                        self.docs.insert(uri.to_owned(), doc);
                    }
                }
            }
            "textDocument/didChange" => {
                if let Some(p) = params {
                    if let Some(uri) = p
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                    {
                        if let Some(Json::Array(changes)) = p.get("contentChanges") {
                            if let Some(text) = changes
                                .last()
                                .and_then(|c| c.get("text"))
                                .and_then(|t| t.as_str())
                            {
                                let doc = analyze_doc(uri, text);
                                outgoing.push(publish_diagnostics_msg(uri, &doc));
                                self.docs.insert(uri.to_owned(), doc);
                            }
                        }
                    }
                }
            }
            "textDocument/didClose" => {
                if let Some(uri) = params
                    .and_then(|p| p.get("textDocument"))
                    .and_then(|td| td.get("uri"))
                    .and_then(|u| u.as_str())
                {
                    self.docs.remove(uri);
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("method", Json::Str("textDocument/publishDiagnostics".into())),
                        (
                            "params",
                            Json::obj(vec![
                                ("uri", Json::Str(uri.to_owned())),
                                ("diagnostics", Json::Array(Vec::new())),
                            ]),
                        ),
                    ]));
                }
            }
            "textDocument/hover" => {
                let res = self.handle_hover(params).unwrap_or(Json::Null);
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", res),
                    ]));
                }
            }
            "textDocument/definition" => {
                let res = self.handle_definition(params).unwrap_or(Json::Null);
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", res),
                    ]));
                }
            }
            "textDocument/documentSymbol" => {
                let res = self.handle_document_symbols(params);
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", res),
                    ]));
                }
            }
            "textDocument/completion" => {
                let res = self.handle_completion(params);
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", res),
                    ]));
                }
            }
            _ => {
                if let Some(req_id) = id {
                    outgoing.push(Json::obj(vec![
                        ("jsonrpc", Json::Str("2.0".into())),
                        ("id", req_id),
                        ("result", Json::Null),
                    ]));
                }
            }
        }
        (outgoing, false)
    }

    fn doc_and_offset<'a>(
        &'a self,
        params: Option<&'a Json>,
    ) -> Option<(&'a str, &'a AnalyzedDoc, u32)> {
        let p = params?;
        let uri = p.get("textDocument")?.get("uri")?.as_str()?;
        let pos = p.get("position")?;
        let line = pos.get("line")?.as_i64()? as usize;
        let ch = pos.get("character")?.as_i64()? as usize;
        let doc = self.docs.get(uri)?;
        let file = doc.sources.get(doc.fid);
        let offset = lsp_pos_to_offset(file, line, ch);
        Some((uri, doc, offset))
    }

    fn handle_hover(&self, params: Option<&Json>) -> Option<Json> {
        let (_uri, doc, offset) = self.doc_and_offset(params)?;
        let hit = find_node_at(&doc.program, offset)?;
        let label = match hit {
            AstHit::Expr(expr) => {
                let ty = doc.tc.node_types.get(&expr.id)?;
                format!(
                    "```swan\n{}\n```",
                    doc.tc.types.format(*ty, &doc.resolution, &doc.interner)
                )
            }
            AstHit::Decl(node_id, name_sym) => {
                let def_id = doc.resolution.node_to_def.get(&node_id)?;
                let ty = doc.tc.def_types.get(def_id)?;
                let name = doc.interner.resolve(name_sym);
                format!(
                    "```swan\n{}: {}\n```",
                    name,
                    doc.tc.types.format(*ty, &doc.resolution, &doc.interner)
                )
            }
        };
        Some(Json::obj(vec![(
            "contents",
            Json::obj(vec![
                ("kind", Json::Str("markdown".into())),
                ("value", Json::Str(label)),
            ]),
        )]))
    }

    fn handle_definition(&self, params: Option<&Json>) -> Option<Json> {
        let (uri, doc, offset) = self.doc_and_offset(params)?;
        let hit = find_node_at(&doc.program, offset)?;
        let node_id = match hit {
            AstHit::Expr(e) => e.id,
            AstHit::Decl(id, _) => id,
        };
        let def_id = doc.resolution.node_to_def.get(&node_id)?;
        let def = doc.resolution.def(*def_id);
        if def.kind == DefKind::BuiltinPrint {
            return None;
        }
        let file = doc.sources.get(doc.fid);
        Some(Json::obj(vec![
            ("uri", Json::Str(uri.to_owned())),
            ("range", span_to_lsp_range(file, def.span)),
        ]))
    }

    fn handle_document_symbols(&self, params: Option<&Json>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        else {
            return Json::Array(Vec::new());
        };
        let Some(doc) = self.docs.get(uri) else {
            return Json::Array(Vec::new());
        };
        let file = doc.sources.get(doc.fid);
        let mut syms = Vec::new();
        for item in &doc.program.items {
            match item {
                Item::Function(f) => {
                    syms.push(Json::obj(vec![
                        ("name", Json::Str(doc.interner.resolve(f.name).to_owned())),
                        ("kind", Json::Int(12)), // Function
                        ("range", span_to_lsp_range(file, f.span)),
                        ("selectionRange", span_to_lsp_range(file, f.name_span)),
                    ]));
                }
                Item::Struct(s) => {
                    let children: Vec<Json> = s
                        .fields
                        .iter()
                        .map(|f| {
                            Json::obj(vec![
                                ("name", Json::Str(doc.interner.resolve(f.name).to_owned())),
                                ("kind", Json::Int(8)), // Field
                                ("range", span_to_lsp_range(file, f.span)),
                                ("selectionRange", span_to_lsp_range(file, f.name_span)),
                            ])
                        })
                        .collect();
                    syms.push(Json::obj(vec![
                        ("name", Json::Str(doc.interner.resolve(s.name).to_owned())),
                        ("kind", Json::Int(23)), // Struct
                        ("range", span_to_lsp_range(file, s.span)),
                        ("selectionRange", span_to_lsp_range(file, s.name_span)),
                        ("children", Json::Array(children)),
                    ]));
                }
                Item::Enum(e) => {
                    let children: Vec<Json> = e
                        .variants
                        .iter()
                        .map(|v| {
                            Json::obj(vec![
                                ("name", Json::Str(doc.interner.resolve(v.name).to_owned())),
                                ("kind", Json::Int(22)), // EnumMember
                                ("range", span_to_lsp_range(file, v.span)),
                                ("selectionRange", span_to_lsp_range(file, v.name_span)),
                            ])
                        })
                        .collect();
                    syms.push(Json::obj(vec![
                        ("name", Json::Str(doc.interner.resolve(e.name).to_owned())),
                        ("kind", Json::Int(10)), // Enum
                        ("range", span_to_lsp_range(file, e.span)),
                        ("selectionRange", span_to_lsp_range(file, e.name_span)),
                        ("children", Json::Array(children)),
                    ]));
                }
                Item::Impl(imp) => {
                    for m in &imp.methods {
                        syms.push(Json::obj(vec![
                            (
                                "name",
                                Json::Str(format!(
                                    "{}.{}",
                                    doc.interner.resolve(imp.target),
                                    doc.interner.resolve(m.name)
                                )),
                            ),
                            ("kind", Json::Int(6)), // Method
                            ("range", span_to_lsp_range(file, m.span)),
                            ("selectionRange", span_to_lsp_range(file, m.name_span)),
                        ]));
                    }
                }
                Item::Import(_) => {}
            }
        }
        Json::Array(syms)
    }

    fn handle_completion(&self, params: Option<&Json>) -> Json {
        let mut items = Vec::new();
        for kw in [
            "mut", "if", "else", "match", "while", "for", "in", "loop", "return", "break",
            "continue", "struct", "enum", "impl", "true", "false",
        ] {
            items.push(Json::obj(vec![
                ("label", Json::Str(kw.into())),
                ("kind", Json::Int(14)), // Keyword
            ]));
        }
        for ty in ["Int", "Float", "Bool", "Char", "String", "Unit"] {
            items.push(Json::obj(vec![
                ("label", Json::Str(ty.into())),
                ("kind", Json::Int(7)), // Class/Type
            ]));
        }
        items.push(Json::obj(vec![
            ("label", Json::Str("print".into())),
            ("kind", Json::Int(3)), // Function
        ]));

        if let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        {
            if let Some(doc) = self.docs.get(uri) {
                for item in &doc.program.items {
                    match item {
                        Item::Function(f) => {
                            items.push(Json::obj(vec![
                                ("label", Json::Str(doc.interner.resolve(f.name).to_owned())),
                                ("kind", Json::Int(3)),
                            ]));
                        }
                        Item::Struct(s) => {
                            items.push(Json::obj(vec![
                                ("label", Json::Str(doc.interner.resolve(s.name).to_owned())),
                                ("kind", Json::Int(22)),
                            ]));
                        }
                        Item::Enum(e) => {
                            items.push(Json::obj(vec![
                                ("label", Json::Str(doc.interner.resolve(e.name).to_owned())),
                                ("kind", Json::Int(13)),
                            ]));
                        }
                        Item::Impl(_) | Item::Import(_) => {}
                    }
                }
            }
        }
        Json::Array(items)
    }
}

fn publish_diagnostics_msg(uri: &str, doc: &AnalyzedDoc) -> Json {
    let file = doc.sources.get(doc.fid);
    let diags: Vec<Json> = doc
        .diags
        .items()
        .iter()
        .map(|d| {
            let sev = match d.severity {
                Severity::Error => 1,
                Severity::Warning => 2,
            };
            Json::obj(vec![
                ("range", span_to_lsp_range(file, d.primary.span)),
                ("severity", Json::Int(sev)),
                ("code", Json::Str(d.code.to_owned())),
                ("source", Json::Str("swan".into())),
                ("message", Json::Str(d.message.clone())),
            ])
        })
        .collect();
    Json::obj(vec![
        ("jsonrpc", Json::Str("2.0".into())),
        ("method", Json::Str("textDocument/publishDiagnostics".into())),
        (
            "params",
            Json::obj(vec![
                ("uri", Json::Str(uri.to_owned())),
                ("diagnostics", Json::Array(diags)),
            ]),
        ),
    ])
}

enum AstHit<'a> {
    Expr(&'a Expr),
    Decl(NodeId, crate::source::Symbol),
}

fn span_contains(span: Span, offset: u32) -> bool {
    offset >= span.start && offset <= span.end
}

fn find_node_at(program: &Program, offset: u32) -> Option<AstHit<'_>> {
    for item in &program.items {
        match item {
            Item::Function(f) if span_contains(f.span, offset) => {
                return find_in_fn(f, offset);
            }
            Item::Impl(imp) if span_contains(imp.span, offset) => {
                for m in &imp.methods {
                    if span_contains(m.span, offset) {
                        return find_in_fn(m, offset);
                    }
                }
            }
            Item::Struct(s) if span_contains(s.name_span, offset) => {
                return Some(AstHit::Decl(s.id, s.name));
            }
            Item::Enum(e) if span_contains(e.name_span, offset) => {
                return Some(AstHit::Decl(e.id, e.name));
            }
            _ => {}
        }
    }
    None
}

fn find_in_fn(f: &FnDecl, offset: u32) -> Option<AstHit<'_>> {
    if span_contains(f.name_span, offset) {
        return Some(AstHit::Decl(f.id, f.name));
    }
    for p in &f.params {
        if span_contains(p.span, offset) {
            return Some(AstHit::Decl(p.id, p.name));
        }
    }
    find_in_block(&f.body, offset)
}

fn find_in_block(b: &Block, offset: u32) -> Option<AstHit<'_>> {
    for stmt in &b.stmts {
        if let Some(hit) = find_in_stmt(stmt, offset) {
            return Some(hit);
        }
    }
    if let Some(tail) = &b.tail {
        if span_contains(tail.span, offset) {
            return find_in_expr(tail, offset);
        }
    }
    None
}

fn find_in_stmt(stmt: &Stmt, offset: u32) -> Option<AstHit<'_>> {
    match stmt {
        Stmt::VarDecl {
            id,
            name,
            name_span,
            init,
            span,
            ..
        } if span_contains(*span, offset) => {
            if span_contains(*name_span, offset) {
                Some(AstHit::Decl(*id, *name))
            } else if span_contains(init.span, offset) {
                find_in_expr(init, offset)
            } else {
                None
            }
        }
        Stmt::Return {
            value: Some(e),
            span,
            ..
        } if span_contains(*span, offset) => {
            if span_contains(e.span, offset) {
                find_in_expr(e, offset)
            } else {
                None
            }
        }
        Stmt::While {
            cond, body, span, ..
        } if span_contains(*span, offset) => {
            if span_contains(cond.span, offset) {
                find_in_expr(cond, offset)
            } else {
                find_in_block(body, offset)
            }
        }
        Stmt::Expr { expr, span, .. } if span_contains(*span, offset) => find_in_expr(expr, offset),
        _ => None,
    }
}

fn find_in_expr(expr: &Expr, offset: u32) -> Option<AstHit<'_>> {
    match &expr.kind {
        ExprKind::Unary { expr: inner, .. } if span_contains(inner.span, offset) => {
            find_in_expr(inner, offset)
        }
        ExprKind::Binary { lhs, rhs, .. } => {
            if span_contains(lhs.span, offset) {
                return find_in_expr(lhs, offset);
            }
            if span_contains(rhs.span, offset) {
                return find_in_expr(rhs, offset);
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::Assign { target, value, .. } => {
            if span_contains(target.span, offset) {
                return find_in_expr(target, offset);
            }
            if span_contains(value.span, offset) {
                return find_in_expr(value, offset);
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::Call { callee, args } => {
            for a in args {
                if span_contains(a.span, offset) {
                    return find_in_expr(a, offset);
                }
            }
            if span_contains(callee.span, offset) {
                return find_in_expr(callee, offset);
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::FieldAccess {
            object, field_span, ..
        } => {
            if span_contains(*field_span, offset) {
                return Some(AstHit::Expr(expr));
            }
            if span_contains(object.span, offset) {
                return find_in_expr(object, offset);
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::StructLit { fields, .. } => {
            for f in fields {
                if span_contains(f.value.span, offset) {
                    return find_in_expr(&f.value, offset);
                }
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::Match { scrutinee, arms } => {
            if span_contains(scrutinee.span, offset) {
                return find_in_expr(scrutinee, offset);
            }
            for arm in arms {
                if span_contains(arm.body.span, offset) {
                    return find_in_expr(&arm.body, offset);
                }
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            if span_contains(cond.span, offset) {
                return find_in_expr(cond, offset);
            }
            if span_contains(then_block.span, offset) {
                return find_in_block(then_block, offset);
            }
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) if span_contains(b.span, offset) => {
                        return find_in_block(b, offset);
                    }
                    ElseBranch::If(e) if span_contains(e.span, offset) => {
                        return find_in_expr(e, offset);
                    }
                    _ => {}
                }
            }
            Some(AstHit::Expr(expr))
        }
        ExprKind::Block(b) => find_in_block(b, offset).or(Some(AstHit::Expr(expr))),
        _ => Some(AstHit::Expr(expr)),
    }
}

pub fn run_stdio_lsp() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut server = LspServer::new();

    loop {
        let mut content_length: Option<usize> = None;
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line)?;
            if n == 0 {
                return Ok(());
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                break;
            }
            if let Some(rest) = trimmed.strip_prefix("Content-Length:") {
                content_length = rest.trim().parse::<usize>().ok();
            }
        }
        let Some(len) = content_length else {
            continue;
        };
        let mut buf = vec![0u8; len];
        reader.read_exact(&mut buf)?;
        let Ok(text) = std::str::from_utf8(&buf) else {
            continue;
        };
        let Ok(msg) = parse_json(text) else {
            continue;
        };
        let (responses, should_exit) = server.handle_message(&msg);
        for resp in responses {
            let encoded = resp.encode();
            write!(writer, "Content-Length: {}\r\n\r\n{}", encoded.len(), encoded)?;
        }
        writer.flush()?;
        if should_exit {
            return Ok(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsp_publishes_diagnostics_and_hover() {
        let mut server = LspServer::new();
        let init = parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        let (out, exit) = server.handle_message(&init);
        assert!(!exit);
        assert_eq!(out.len(), 1);

        let open = parse_json(
            r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///test.swan","languageId":"swan","version":1,"text":"add(a: Int, b: Int) -> Int {\n    a + b\n}\nmain() {\n    x := add(1, 2)\n    print(x)\n}"}}}"#,
        )
        .unwrap();
        let (diag_msgs, _) = server.handle_message(&open);
        let diags = diag_msgs[0]
            .get("params")
            .unwrap()
            .get("diagnostics")
            .unwrap();
        assert_eq!(diags, &Json::Array(Vec::new()));

        let hover = parse_json(
            r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///test.swan"},"position":{"line":4,"character":4}}}"#,
        )
        .unwrap();
        let (hover_out, _) = server.handle_message(&hover);
        let encoded = hover_out[0].encode();
        assert!(encoded.contains("Int"));
    }
}
