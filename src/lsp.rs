use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;

use crate::ast::*;
use crate::diagnostics::{DiagnosticBag, Severity};
use crate::driver::load_imports;
use crate::lexer::lex;
use crate::mir::lower_program;
use crate::ownership::check_ownership;
use crate::parser::parse_with_id_start;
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

fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let raw = rest.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(h), Some(l)) = (
                (raw[i + 1] as char).to_digit(16),
                (raw[i + 2] as char).to_digit(16),
            )
        {
            bytes.push(((h << 4) | l) as u8);
            i += 3;
            continue;
        }
        bytes.push(raw[i]);
        i += 1;
    }
    let decoded = String::from_utf8(bytes).ok()?;
    let trimmed =
        if cfg!(windows) && decoded.starts_with('/') && decoded.as_bytes().get(2) == Some(&b':') {
            &decoded[1..]
        } else {
            &decoded
        };
    Some(PathBuf::from(trimmed))
}

fn analyze_doc(uri: &str, text: &str) -> AnalyzedDoc {
    let mut sources = SourceMap::new();
    let fid = sources.add_file(uri, text);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();
    let tokens = lex(fid, text, &mut interner, &mut diags);
    let (mut program, mut next_id) = parse_with_id_start(&tokens, &mut interner, &mut diags, 0);
    if let Some(path) = uri_to_path(uri)
        && let Some(dir) = path.parent()
    {
        let mut visiting = HashSet::new();
        if let Ok(canon) = path.canonicalize() {
            visiting.insert(canon);
        }
        load_imports(
            &mut program,
            dir,
            &mut sources,
            &mut interner,
            &mut diags,
            &mut visiting,
            &mut next_id,
        );
    }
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
                            (
                                "semanticTokensProvider",
                                Json::obj(vec![
                                    (
                                        "legend",
                                        Json::obj(vec![
                                            (
                                                "tokenTypes",
                                                Json::Array(
                                                    SEMANTIC_TOKEN_TYPES
                                                        .iter()
                                                        .map(|s| Json::Str((*s).into()))
                                                        .collect(),
                                                ),
                                            ),
                                            (
                                                "tokenModifiers",
                                                Json::Array(
                                                    SEMANTIC_TOKEN_MODIFIERS
                                                        .iter()
                                                        .map(|s| Json::Str((*s).into()))
                                                        .collect(),
                                                ),
                                            ),
                                        ]),
                                    ),
                                    ("full", Json::Bool(true)),
                                ]),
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
                if let Some(td) = params.and_then(|p| p.get("textDocument"))
                    && let (Some(uri), Some(text)) = (
                        td.get("uri").and_then(|u| u.as_str()),
                        td.get("text").and_then(|t| t.as_str()),
                    )
                {
                    let doc = analyze_doc(uri, text);
                    outgoing.push(publish_diagnostics_msg(uri, &doc));
                    self.docs.insert(uri.to_owned(), doc);
                }
            }
            "textDocument/didChange" => {
                if let Some(p) = params
                    && let Some(uri) = p
                        .get("textDocument")
                        .and_then(|td| td.get("uri"))
                        .and_then(|u| u.as_str())
                    && let Some(Json::Array(changes)) = p.get("contentChanges")
                    && let Some(text) = changes
                        .last()
                        .and_then(|c| c.get("text"))
                        .and_then(|t| t.as_str())
                {
                    let doc = analyze_doc(uri, text);
                    outgoing.push(publish_diagnostics_msg(uri, &doc));
                    self.docs.insert(uri.to_owned(), doc);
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
                        (
                            "method",
                            Json::Str("textDocument/publishDiagnostics".into()),
                        ),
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
            "textDocument/semanticTokens/full" => {
                let res = self.handle_semantic_tokens(params);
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
                Item::Trait(t) => {
                    syms.push(Json::obj(vec![
                        ("name", Json::Str(doc.interner.resolve(t.name).to_owned())),
                        ("kind", Json::Int(11)), // Interface
                        ("range", span_to_lsp_range(file, t.span)),
                        ("selectionRange", span_to_lsp_range(file, t.name_span)),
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
            "continue", "struct", "enum", "impl", "fn", "true", "false",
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
            && let Some(doc) = self.docs.get(uri)
        {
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
                    Item::Trait(_) | Item::Impl(_) | Item::Import(_) => {}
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
        .filter(|d| d.primary.span.file == doc.fid)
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
        (
            "method",
            Json::Str("textDocument/publishDiagnostics".into()),
        ),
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
            Item::Trait(t) if span_contains(t.name_span, offset) => {
                return Some(AstHit::Decl(t.id, t.name));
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
    if let Some(tail) = &b.tail
        && span_contains(tail.span, offset)
    {
        return find_in_expr(tail, offset);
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
        Stmt::TupleDecl {
            bindings,
            init,
            span,
            ..
        } if span_contains(*span, offset) => {
            for b in bindings {
                if span_contains(b.span, offset) {
                    return Some(AstHit::Decl(b.id, b.name));
                }
            }
            if span_contains(init.span, offset) {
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
        ExprKind::Unary { expr: inner, .. } | ExprKind::Cast { expr: inner, .. }
            if span_contains(inner.span, offset) =>
        {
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
        ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async(b) => {
            find_in_block(b, offset).or(Some(AstHit::Expr(expr)))
        }
        ExprKind::Await(inner) if span_contains(inner.span, offset) => find_in_expr(inner, offset),
        ExprKind::IfLet {
            expr: scrut,
            then_block,
            else_branch,
            ..
        } => {
            if span_contains(scrut.span, offset) {
                return find_in_expr(scrut, offset);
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
            write!(
                writer,
                "Content-Length: {}\r\n\r\n{}",
                encoded.len(),
                encoded
            )?;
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
        let init =
            parse_json(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#).unwrap();
        let (out, exit) = server.handle_message(&init);
        assert!(!exit);
        assert_eq!(out.len(), 1);

        let open = parse_json(
            r#"{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":"file:///test.swan","languageId":"swan","version":1,"text":"fn add(a: Int, b: Int) -> Int {\n    a + b\n}\n\nfn main() {\n    x := add(1, 2)\n    print(x)\n}\n"}}}"#,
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
            r#"{"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":"file:///test.swan"},"position":{"line":5,"character":4}}}"#,
        )
        .unwrap();
        let (hover_out, _) = server.handle_message(&hover);
        let encoded = hover_out[0].encode();
        assert!(encoded.contains("Int"));

        let sem = parse_json(
            r#"{"jsonrpc":"2.0","id":3,"method":"textDocument/semanticTokens/full","params":{"textDocument":{"uri":"file:///test.swan"}}}"#,
        )
        .unwrap();
        let (sem_out, _) = server.handle_message(&sem);
        let data = sem_out[0].get("result").unwrap().get("data").unwrap();
        match data {
            Json::Array(arr) => assert!(!arr.is_empty() && arr.len() % 5 == 0),
            other => panic!("expected semantic token data array, got {:?}", other),
        }
    }
}

const SEMANTIC_TOKEN_TYPES: &[&str] = &[
    "function",
    "method",
    "parameter",
    "variable",
    "type",
    "struct",
    "enum",
    "enumMember",
    "property",
    "namespace",
    "typeParameter",
];

const SEMANTIC_TOKEN_MODIFIERS: &[&str] = &["declaration", "readonly", "defaultLibrary"];

const TOK_FUNCTION: u32 = 0;
const TOK_METHOD: u32 = 1;
const TOK_PARAMETER: u32 = 2;
const TOK_VARIABLE: u32 = 3;
const TOK_TYPE: u32 = 4;
const TOK_STRUCT: u32 = 5;
const TOK_ENUM: u32 = 6;
const TOK_ENUM_MEMBER: u32 = 7;
const TOK_PROPERTY: u32 = 8;
const TOK_NAMESPACE: u32 = 9;

const MOD_DECLARATION: u32 = 1 << 0;
const MOD_READONLY: u32 = 1 << 1;
const MOD_DEFAULT_LIBRARY: u32 = 1 << 2;

#[derive(Clone, Copy)]
struct SemToken {
    start: u32,
    end: u32,
    kind: u32,
    mods: u32,
}

impl LspServer {
    fn handle_semantic_tokens(&self, params: Option<&Json>) -> Json {
        let Some(uri) = params
            .and_then(|p| p.get("textDocument"))
            .and_then(|td| td.get("uri"))
            .and_then(|u| u.as_str())
        else {
            return Json::obj(vec![("data", Json::Array(Vec::new()))]);
        };
        let Some(doc) = self.docs.get(uri) else {
            return Json::obj(vec![("data", Json::Array(Vec::new()))]);
        };

        let file = doc.sources.get(doc.fid);
        let mut tokens = Vec::new();
        for item in &doc.program.items {
            collect_item_tokens(item, doc, file, &mut tokens);
        }

        tokens.sort_by_key(|t| (t.start, t.end));
        let mut data = Vec::with_capacity(tokens.len() * 5);
        let mut prev_line = 0usize;
        let mut prev_col = 0usize;
        let mut last_end = 0u32;

        for tok in tokens {
            if tok.end <= tok.start || tok.start < last_end {
                continue;
            }
            let (sl, sc) = file.line_col(tok.start);
            let (el, ec) = file.line_col(tok.end);
            if sl != el {
                continue;
            }
            let line = sl.saturating_sub(1);
            let col = sc.saturating_sub(1);
            let len = ec.saturating_sub(sc);
            if len == 0 {
                continue;
            }
            let delta_line = line - prev_line;
            let delta_start = if delta_line == 0 { col - prev_col } else { col };
            data.push(Json::Int(delta_line as i64));
            data.push(Json::Int(delta_start as i64));
            data.push(Json::Int(len as i64));
            data.push(Json::Int(tok.kind as i64));
            data.push(Json::Int(tok.mods as i64));
            prev_line = line;
            prev_col = col;
            last_end = tok.end;
        }

        Json::obj(vec![("data", Json::Array(data))])
    }
}

fn find_name_span(file: &SourceFile, container: Span, name: &str) -> Option<Span> {
    let start = container.start as usize;
    let end = (container.end as usize).min(file.source.len());
    if start >= end || name.is_empty() {
        return None;
    }
    let slice = &file.source[start..end];
    let rel = slice.find(name)?;
    let abs_start = (start + rel) as u32;
    Some(Span::new(
        container.file,
        abs_start,
        abs_start + name.len() as u32,
    ))
}

fn push_type_tokens(ty: &TypeExpr, doc: &AnalyzedDoc, file: &SourceFile, out: &mut Vec<SemToken>) {
    match ty {
        TypeExpr::Named {
            name,
            type_args,
            span,
        } => {
            let name_str = doc.interner.resolve(*name);
            let is_builtin = matches!(
                name_str,
                "Int" | "Float" | "Bool" | "Char" | "String" | "Option" | "Result"
            );
            if let Some(ns) = find_name_span(file, *span, name_str) {
                let (kind, mods) = if is_builtin {
                    (TOK_TYPE, MOD_DEFAULT_LIBRARY)
                } else {
                    (TOK_TYPE, 0)
                };
                out.push(SemToken {
                    start: ns.start,
                    end: ns.end,
                    kind,
                    mods,
                });
            }
            for arg in type_args {
                push_type_tokens(arg, doc, file, out);
            }
        }
        TypeExpr::Array { elem, .. } => push_type_tokens(elem, doc, file, out),
        TypeExpr::Tuple { elems, .. } => {
            for e in elems {
                push_type_tokens(e, doc, file, out);
            }
        }
        TypeExpr::Function { params, ret, .. } => {
            for p in params {
                push_type_tokens(p, doc, file, out);
            }
            push_type_tokens(ret, doc, file, out);
        }
        TypeExpr::Unit { .. } => {}
        TypeExpr::Ref { inner, .. } => push_type_tokens(inner, doc, file, out),
    }
}

fn collect_fn_tokens(
    f: &FnDecl,
    is_method: bool,
    doc: &AnalyzedDoc,
    file: &SourceFile,
    out: &mut Vec<SemToken>,
) {
    out.push(SemToken {
        start: f.name_span.start,
        end: f.name_span.end,
        kind: if is_method { TOK_METHOD } else { TOK_FUNCTION },
        mods: MOD_DECLARATION,
    });
    for param in &f.params {
        if !param.is_self {
            let name_str = doc.interner.resolve(param.name);
            if let Some(ns) = find_name_span(file, param.span, name_str) {
                let mods = if param.mode == ParamMode::Mut {
                    MOD_DECLARATION
                } else {
                    MOD_DECLARATION | MOD_READONLY
                };
                out.push(SemToken {
                    start: ns.start,
                    end: ns.end,
                    kind: TOK_PARAMETER,
                    mods,
                });
            }
        }
        if let Some(ty) = &param.ty {
            push_type_tokens(ty, doc, file, out);
        }
    }
    if let Some(ret) = &f.return_type {
        push_type_tokens(ret, doc, file, out);
    }
    collect_block_tokens(&f.body, doc, file, out);
}

fn collect_item_tokens(item: &Item, doc: &AnalyzedDoc, file: &SourceFile, out: &mut Vec<SemToken>) {
    match item {
        Item::Function(f) => collect_fn_tokens(f, false, doc, file, out),
        Item::Struct(s) => {
            out.push(SemToken {
                start: s.name_span.start,
                end: s.name_span.end,
                kind: TOK_STRUCT,
                mods: MOD_DECLARATION,
            });
            for field in &s.fields {
                out.push(SemToken {
                    start: field.name_span.start,
                    end: field.name_span.end,
                    kind: TOK_PROPERTY,
                    mods: MOD_DECLARATION,
                });
                push_type_tokens(&field.ty, doc, file, out);
            }
        }
        Item::Enum(e) => {
            out.push(SemToken {
                start: e.name_span.start,
                end: e.name_span.end,
                kind: TOK_ENUM,
                mods: MOD_DECLARATION,
            });
            for v in &e.variants {
                out.push(SemToken {
                    start: v.name_span.start,
                    end: v.name_span.end,
                    kind: TOK_ENUM_MEMBER,
                    mods: MOD_DECLARATION,
                });
                for vf in &v.fields {
                    push_type_tokens(&vf.ty, doc, file, out);
                }
            }
        }
        Item::Trait(t) => {
            out.push(SemToken {
                start: t.name_span.start,
                end: t.name_span.end,
                kind: TOK_TYPE,
                mods: MOD_DECLARATION,
            });
        }
        Item::Impl(imp) => {
            out.push(SemToken {
                start: imp.target_span.start,
                end: imp.target_span.end,
                kind: TOK_STRUCT,
                mods: 0,
            });
            for m in &imp.methods {
                collect_fn_tokens(m, true, doc, file, out);
            }
        }
        Item::Import(imp) => {
            for seg in &imp.path {
                let seg_str = doc.interner.resolve(*seg);
                if let Some(ns) = find_name_span(file, imp.span, seg_str) {
                    out.push(SemToken {
                        start: ns.start,
                        end: ns.end,
                        kind: TOK_NAMESPACE,
                        mods: 0,
                    });
                }
            }
        }
    }
}

fn collect_block_tokens(
    block: &Block,
    doc: &AnalyzedDoc,
    file: &SourceFile,
    out: &mut Vec<SemToken>,
) {
    for stmt in &block.stmts {
        match stmt {
            Stmt::VarDecl {
                mutable,
                name_span,
                ty,
                init,
                ..
            } => {
                let mods = if *mutable {
                    MOD_DECLARATION
                } else {
                    MOD_DECLARATION | MOD_READONLY
                };
                out.push(SemToken {
                    start: name_span.start,
                    end: name_span.end,
                    kind: TOK_VARIABLE,
                    mods,
                });
                if let Some(ty) = ty {
                    push_type_tokens(ty, doc, file, out);
                }
                collect_expr_tokens(init, false, doc, file, out);
            }
            Stmt::TupleDecl { bindings, init, .. } => {
                for b in bindings {
                    let mods = if b.mutable {
                        MOD_DECLARATION
                    } else {
                        MOD_DECLARATION | MOD_READONLY
                    };
                    out.push(SemToken {
                        start: b.span.start,
                        end: b.span.end,
                        kind: TOK_VARIABLE,
                        mods,
                    });
                }
                collect_expr_tokens(init, false, doc, file, out);
            }
            Stmt::Return {
                value: Some(val), ..
            } => collect_expr_tokens(val, false, doc, file, out),
            Stmt::While { cond, body, .. } => {
                collect_expr_tokens(cond, false, doc, file, out);
                collect_block_tokens(body, doc, file, out);
            }
            Stmt::Loop { body, .. } => collect_block_tokens(body, doc, file, out),
            Stmt::For {
                var_span,
                iter,
                body,
                ..
            } => {
                out.push(SemToken {
                    start: var_span.start,
                    end: var_span.end,
                    kind: TOK_VARIABLE,
                    mods: MOD_DECLARATION | MOD_READONLY,
                });
                collect_expr_tokens(iter, false, doc, file, out);
                collect_block_tokens(body, doc, file, out);
            }
            Stmt::Expr { expr, .. } => collect_expr_tokens(expr, false, doc, file, out),
            Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::FnDecl { decl, .. } => {
                collect_fn_tokens(decl, false, doc, file, out);
            }
        }
    }
    if let Some(tail) = &block.tail {
        collect_expr_tokens(tail, false, doc, file, out);
    }
}

fn collect_pattern_tokens(
    pat: &Pattern,
    doc: &AnalyzedDoc,
    _file: &SourceFile,
    out: &mut Vec<SemToken>,
) {
    match pat {
        Pattern::Binding { span, .. } => {
            out.push(SemToken {
                start: span.start,
                end: span.end,
                kind: TOK_VARIABLE,
                mods: MOD_DECLARATION | MOD_READONLY,
            });
        }
        Pattern::EnumVariant {
            enum_span,
            variant_span,
            bindings,
            ..
        } => {
            out.push(SemToken {
                start: enum_span.start,
                end: enum_span.end,
                kind: TOK_ENUM,
                mods: 0,
            });
            out.push(SemToken {
                start: variant_span.start,
                end: variant_span.end,
                kind: TOK_ENUM_MEMBER,
                mods: 0,
            });
            for b in bindings {
                collect_pattern_tokens(b, doc, _file, out);
            }
        }
        Pattern::Constructor {
            name,
            name_span,
            bindings,
            ..
        } => {
            let name_str = doc.interner.resolve(*name);
            let mods = if matches!(name_str, "Some" | "None" | "Ok" | "Err") {
                MOD_DEFAULT_LIBRARY
            } else {
                0
            };
            out.push(SemToken {
                start: name_span.start,
                end: name_span.end,
                kind: TOK_ENUM_MEMBER,
                mods,
            });
            for b in bindings {
                collect_pattern_tokens(b, doc, _file, out);
            }
        }
        Pattern::Wildcard(_) | Pattern::Literal(_, _) => {}
    }
}

fn collect_expr_tokens(
    expr: &Expr,
    is_callee: bool,
    doc: &AnalyzedDoc,
    file: &SourceFile,
    out: &mut Vec<SemToken>,
) {
    match &expr.kind {
        ExprKind::Var(sym) => {
            if let Some(def_id) = doc.resolution.node_to_def.get(&expr.id) {
                let def = doc.resolution.def(*def_id);
                let (kind, mods) = match def.kind {
                    DefKind::Function => (TOK_FUNCTION, 0),
                    DefKind::Method => (TOK_METHOD, 0),
                    DefKind::BuiltinPrint | DefKind::BuiltinAssert | DefKind::BuiltinPanic => {
                        (TOK_FUNCTION, MOD_DEFAULT_LIBRARY)
                    }
                    DefKind::StdBuiltin { .. } => (TOK_FUNCTION, MOD_DEFAULT_LIBRARY),
                    DefKind::Struct => (TOK_STRUCT, 0),
                    DefKind::Trait => (TOK_TYPE, 0),
                    DefKind::Enum => (TOK_ENUM, 0),
                    DefKind::EnumVariant => {
                        let name_str = doc.interner.resolve(*sym);
                        let mods = if matches!(name_str, "Some" | "None" | "Ok" | "Err") {
                            MOD_DEFAULT_LIBRARY
                        } else {
                            0
                        };
                        (TOK_ENUM_MEMBER, mods)
                    }
                    DefKind::Module => (TOK_NAMESPACE, 0),
                    DefKind::Param { mode } => (
                        TOK_PARAMETER,
                        if mode == ParamMode::Mut {
                            0
                        } else {
                            MOD_READONLY
                        },
                    ),
                    DefKind::Local { mutable } => {
                        (TOK_VARIABLE, if mutable { 0 } else { MOD_READONLY })
                    }
                };
                out.push(SemToken {
                    start: expr.span.start,
                    end: expr.span.end,
                    kind,
                    mods,
                });
            }
        }
        ExprKind::StringInterp(parts) => {
            for part in parts {
                if let InterpPart::Expr(inner) = part {
                    collect_expr_tokens(inner, false, doc, file, out);
                }
            }
        }
        ExprKind::Unary { expr: inner, .. } | ExprKind::Try(inner) => {
            collect_expr_tokens(inner, false, doc, file, out);
        }
        ExprKind::Cast { expr: inner, ty } => {
            collect_expr_tokens(inner, false, doc, file, out);
            push_type_tokens(ty, doc, file, out);
        }
        ExprKind::Binary { lhs, rhs, .. } | ExprKind::Pipe { lhs, rhs } => {
            collect_expr_tokens(lhs, false, doc, file, out);
            collect_expr_tokens(rhs, false, doc, file, out);
        }
        ExprKind::Assign { target, value, .. } => {
            collect_expr_tokens(target, false, doc, file, out);
            collect_expr_tokens(value, false, doc, file, out);
        }
        ExprKind::Call { callee, args } => {
            collect_expr_tokens(callee, true, doc, file, out);
            for arg in args {
                collect_expr_tokens(arg, false, doc, file, out);
            }
        }
        ExprKind::Closure { params, body } => {
            for p in params {
                let name_str = doc.interner.resolve(p.name);
                if let Some(ns) = find_name_span(file, p.span, name_str) {
                    out.push(SemToken {
                        start: ns.start,
                        end: ns.end,
                        kind: TOK_PARAMETER,
                        mods: MOD_DECLARATION | MOD_READONLY,
                    });
                }
                if let Some(ty) = &p.ty {
                    push_type_tokens(ty, doc, file, out);
                }
            }
            collect_expr_tokens(body, false, doc, file, out);
        }
        ExprKind::FieldAccess {
            object, field_span, ..
        } => {
            collect_expr_tokens(object, false, doc, file, out);
            out.push(SemToken {
                start: field_span.start,
                end: field_span.end,
                kind: if is_callee { TOK_METHOD } else { TOK_PROPERTY },
                mods: 0,
            });
        }
        ExprKind::Index { target, index } => {
            collect_expr_tokens(target, false, doc, file, out);
            collect_expr_tokens(index, false, doc, file, out);
        }
        ExprKind::TupleIndex { target, .. } => {
            collect_expr_tokens(target, false, doc, file, out);
        }
        ExprKind::ArrayLit(items) | ExprKind::TupleLit(items) | ExprKind::SetLit(items) => {
            for item in items {
                collect_expr_tokens(item, false, doc, file, out);
            }
        }
        ExprKind::MapLit(pairs) => {
            for (k, v) in pairs {
                collect_expr_tokens(k, false, doc, file, out);
                collect_expr_tokens(v, false, doc, file, out);
            }
        }
        ExprKind::StructLit {
            name_span,
            type_args,
            fields,
            ..
        } => {
            out.push(SemToken {
                start: name_span.start,
                end: name_span.end,
                kind: TOK_STRUCT,
                mods: 0,
            });
            for ta in type_args {
                push_type_tokens(ta, doc, file, out);
            }
            for f in fields {
                out.push(SemToken {
                    start: f.name_span.start,
                    end: f.name_span.end,
                    kind: TOK_PROPERTY,
                    mods: 0,
                });
                collect_expr_tokens(&f.value, false, doc, file, out);
            }
        }
        ExprKind::Match { scrutinee, arms } => {
            collect_expr_tokens(scrutinee, false, doc, file, out);
            for arm in arms {
                collect_pattern_tokens(&arm.pattern, doc, file, out);
                collect_expr_tokens(&arm.body, false, doc, file, out);
            }
        }
        ExprKind::If {
            cond,
            then_block,
            else_branch,
        } => {
            collect_expr_tokens(cond, false, doc, file, out);
            collect_block_tokens(then_block, doc, file, out);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => collect_block_tokens(b, doc, file, out),
                    ElseBranch::If(e) => collect_expr_tokens(e, false, doc, file, out),
                }
            }
        }
        ExprKind::IfLet {
            pattern,
            expr: scrut,
            then_block,
            else_branch,
        } => {
            collect_expr_tokens(scrut, false, doc, file, out);
            collect_pattern_tokens(pattern, doc, file, out);
            collect_block_tokens(then_block, doc, file, out);
            if let Some(eb) = else_branch {
                match eb {
                    ElseBranch::Block(b) => collect_block_tokens(b, doc, file, out),
                    ElseBranch::If(e) => collect_expr_tokens(e, false, doc, file, out),
                }
            }
        }
        ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async(b) => {
            collect_block_tokens(b, doc, file, out);
        }
        ExprKind::Await(inner) => collect_expr_tokens(inner, false, doc, file, out),
        ExprKind::Literal(_) => {}
    }
}
