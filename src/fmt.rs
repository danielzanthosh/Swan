use crate::ast::*;
use crate::diagnostics::DiagnosticBag;
use crate::lexer::lex;
use crate::parser::parse;
use crate::source::{SourceMap, Span, StringInterner, Symbol};

#[derive(Debug, Clone)]
struct Comment {
    start: u32,
    text: String,
}

/// Formats Swan source code using the Swan lexer and parser.
/// Returns `Err(diagnostics)` on malformed source without modifying the input.
pub fn format_source(source: &str) -> Result<String, String> {
    let mut sources = SourceMap::new();
    let fid = sources.add_file("<fmt>", source);
    let mut interner = StringInterner::new();
    let mut diags = DiagnosticBag::new();

    let tokens = lex(fid, source, &mut interner, &mut diags);
    let program = parse(&tokens, &mut interner, &mut diags);
    if diags.has_errors() {
        return Err(diags.render_all(&sources));
    }

    let comments = extract_comments(source);
    let mut fmt = Formatter {
        interner: &interner,
        comments: &comments,
        comment_idx: 0,
        out: String::with_capacity(source.len()),
        indent: 0,
    };
    fmt.format_program(&program);
    Ok(fmt.out)
}

fn extract_comments(src: &str) -> Vec<Comment> {
    let bytes = src.as_bytes();
    let mut comments = Vec::new();
    let mut i = 0usize;
    let mut in_string = false;
    let mut in_char = false;
    let mut interp_depth = 0usize;

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if b == b'\\' {
                if bytes.get(i + 1) == Some(&b'(') {
                    in_string = false;
                    interp_depth += 1;
                    i += 2;
                    continue;
                }
                i += 2;
                continue;
            }
            if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }
        if in_char {
            if b == b'\\' {
                i += 2;
                continue;
            }
            if b == b'\'' {
                in_char = false;
            }
            i += 1;
            continue;
        }
        if interp_depth > 0 && b == b')' {
            interp_depth -= 1;
            in_string = true;
            i += 1;
            continue;
        }
        if b == b'"' {
            in_string = true;
            i += 1;
            continue;
        }
        if b == b'\'' {
            in_char = true;
            i += 1;
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let start = i;
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            comments.push(Comment {
                start: start as u32,
                text: src[start..i].trim_end_matches('\r').to_owned(),
            });
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let start = i;
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            comments.push(Comment {
                start: start as u32,
                text: src[start..i].to_owned(),
            });
            continue;
        }
        i += 1;
    }
    comments
}

struct Formatter<'a> {
    interner: &'a StringInterner,
    comments: &'a [Comment],
    comment_idx: usize,
    out: String,
    indent: usize,
}

impl<'a> Formatter<'a> {
    fn push_sym(&mut self, s: Symbol) {
        self.out.push_str(self.interner.resolve(s));
    }

    fn push_indent(&mut self) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn emit_comments_before(&mut self, offset: u32) {
        while self.comment_idx < self.comments.len()
            && self.comments[self.comment_idx].start < offset
        {
            let text = self.comments[self.comment_idx].text.clone();
            self.push_indent();
            self.out.push_str(&text);
            self.out.push('\n');
            self.comment_idx += 1;
        }
    }

    fn format_program(&mut self, program: &Program) {
        for (idx, item) in program.items.iter().enumerate() {
            if idx > 0 {
                self.out.push('\n');
            }
            let span = item_span(item);
            self.emit_comments_before(span.start);
            self.format_item(item);
            self.out.push('\n');
        }
        self.emit_comments_before(u32::MAX);
    }

    fn format_item(&mut self, item: &Item) {
        match item {
            Item::Import(imp) => {
                self.out.push_str("import ");
                for (i, seg) in imp.path.iter().enumerate() {
                    if i > 0 {
                        self.out.push('.');
                    }
                    self.push_sym(*seg);
                }
                if let Some(alias) = imp.alias {
                    self.out.push_str(" as ");
                    self.push_sym(alias);
                }
            }
            Item::Struct(s) => {
                if s.is_pub {
                    self.out.push_str("pub ");
                }
                self.out.push_str("struct ");
                self.push_sym(s.name);
                self.format_generic_params(&s.generic_params);
                self.out.push_str(" {\n");
                self.indent += 1;
                for f in &s.fields {
                    self.emit_comments_before(f.span.start);
                    self.push_indent();
                    self.push_sym(f.name);
                    self.out.push_str(": ");
                    self.format_type_expr(&f.ty);
                    self.out.push('\n');
                }
                self.indent -= 1;
                self.out.push('}');
            }
            Item::Enum(e) => {
                if e.is_pub {
                    self.out.push_str("pub ");
                }
                self.out.push_str("enum ");
                self.push_sym(e.name);
                self.format_generic_params(&e.generic_params);
                self.out.push_str(" {\n");
                self.indent += 1;
                for v in &e.variants {
                    self.emit_comments_before(v.span.start);
                    self.push_indent();
                    self.push_sym(v.name);
                    if !v.fields.is_empty() {
                        self.out.push('(');
                        for (i, vf) in v.fields.iter().enumerate() {
                            if i > 0 {
                                self.out.push_str(", ");
                            }
                            if let Some(n) = vf.name {
                                self.push_sym(n);
                                self.out.push_str(": ");
                            }
                            self.format_type_expr(&vf.ty);
                        }
                        self.out.push(')');
                    }
                    self.out.push('\n');
                }
                self.indent -= 1;
                self.out.push('}');
            }
            Item::Impl(imp) => {
                self.out.push_str("impl ");
                if let Some(tn) = imp.trait_name {
                    self.push_sym(tn);
                    self.out.push_str(" for ");
                }
                self.push_sym(imp.target);
                self.format_generic_params(&imp.generic_params);
                self.out.push_str(" {\n");
                self.indent += 1;
                for (i, m) in imp.methods.iter().enumerate() {
                    if i > 0 {
                        self.out.push('\n');
                    }
                    self.emit_comments_before(m.span.start);
                    self.push_indent();
                    self.format_fn(m);
                    self.out.push('\n');
                }
                self.indent -= 1;
                self.out.push('}');
            }
            Item::Trait(t) => {
                if t.is_pub {
                    self.out.push_str("pub ");
                }
                self.out.push_str("trait ");
                self.push_sym(t.name);
                self.out.push_str(" {\n");
                self.indent += 1;
                for m in &t.methods {
                    self.push_indent();
                    self.out.push_str("fn ");
                    self.push_sym(m.name);
                    self.out.push('(');
                    for (i, p) in m.params.iter().enumerate() {
                        if i > 0 {
                            self.out.push_str(", ");
                        }
                        if p.is_self {
                            if p.mode == ParamMode::Mut {
                                self.out.push_str("mut ");
                            }
                            self.out.push_str("self");
                        } else {
                            if p.mode == ParamMode::Mut {
                                self.out.push_str("mut ");
                            } else if p.mode == ParamMode::Own {
                                self.out.push_str("own ");
                            }
                            self.push_sym(p.name);
                            if let Some(ty) = &p.ty {
                                self.out.push_str(": ");
                                self.format_type_expr(ty);
                            }
                        }
                    }
                    self.out.push(')');
                    if let Some(ret) = &m.ret_type {
                        self.out.push_str(" -> ");
                        self.format_type_expr(ret);
                    }
                    self.out.push('\n');
                }
                self.indent -= 1;
                self.out.push('}');
            }
            Item::Function(f) => {
                self.format_fn(f);
            }
        }
    }

    fn format_generic_params(&mut self, gps: &[Symbol]) {
        if gps.is_empty() {
            return;
        }
        self.out.push('<');
        for (i, g) in gps.iter().enumerate() {
            if i > 0 {
                self.out.push_str(", ");
            }
            self.push_sym(*g);
        }
        self.out.push('>');
    }

    fn format_generic_params_with_bounds(&mut self, gps: &[Symbol], bounds: &[(Symbol, Symbol)]) {
        if gps.is_empty() {
            return;
        }
        self.out.push('<');
        for (i, g) in gps.iter().enumerate() {
            if i > 0 {
                self.out.push_str(", ");
            }
            self.push_sym(*g);
            let mut first = true;
            for (p, t) in bounds {
                if p == g {
                    if first {
                        self.out.push_str(": ");
                        first = false;
                    } else {
                        self.out.push_str(" + ");
                    }
                    self.push_sym(*t);
                }
            }
        }
        self.out.push('>');
    }

    fn format_fn(&mut self, f: &FnDecl) {
        if f.is_pub {
            self.out.push_str("pub ");
        }
        self.out.push_str("fn ");
        self.push_sym(f.name);
        self.format_generic_params_with_bounds(&f.generic_params, &f.generic_bounds);
        self.out.push('(');
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 {
                self.out.push_str(", ");
            }
            if p.is_self {
                if p.mutable {
                    self.out.push_str("mut ");
                }
                self.out.push_str("self");
            } else {
                match p.mode {
                    ParamMode::Own => self.out.push_str("own "),
                    ParamMode::Mut => self.out.push_str("mut "),
                    ParamMode::Borrow => {}
                }
                self.push_sym(p.name);
                if let Some(ty) = &p.ty {
                    self.out.push_str(": ");
                    self.format_type_expr(ty);
                }
            }
        }
        self.out.push(')');
        if let Some(ret) = &f.return_type {
            self.out.push_str(" -> ");
            self.format_type_expr(ret);
        }
        self.out.push(' ');
        self.format_block(&f.body);
    }

    fn format_type_expr(&mut self, ty: &TypeExpr) {
        match ty {
            TypeExpr::Unit { .. } => self.out.push_str("()"),
            TypeExpr::Ref { mutable, inner, .. } => {
                self.out.push('&');
                if *mutable {
                    self.out.push_str("mut ");
                }
                self.format_type_expr(inner);
            }
            TypeExpr::Named {
                name, type_args, ..
            } => {
                self.push_sym(*name);
                if !type_args.is_empty() {
                    self.out.push('<');
                    for (i, a) in type_args.iter().enumerate() {
                        if i > 0 {
                            self.out.push_str(", ");
                        }
                        self.format_type_expr(a);
                    }
                    self.out.push('>');
                }
            }
            TypeExpr::Array { elem, .. } => {
                self.out.push('[');
                self.format_type_expr(elem);
                self.out.push(']');
            }
            TypeExpr::Tuple { elems, .. } => {
                self.out.push('(');
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_type_expr(e);
                }
                self.out.push(')');
            }
            TypeExpr::Function { params, ret, .. } => {
                self.out.push('(');
                for (i, p) in params.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_type_expr(p);
                }
                self.out.push_str(") -> ");
                self.format_type_expr(ret);
            }
        }
    }

    fn format_block(&mut self, block: &Block) {
        self.out.push_str("{\n");
        self.indent += 1;
        for stmt in &block.stmts {
            self.emit_comments_before(stmt_span(stmt).start);
            self.push_indent();
            self.format_stmt(stmt);
            self.out.push('\n');
        }
        if let Some(tail) = &block.tail {
            self.emit_comments_before(tail.span.start);
            self.push_indent();
            self.format_expr(tail, 0);
            self.out.push('\n');
        }
        self.emit_comments_before(block.span.end);
        self.indent -= 1;
        self.push_indent();
        self.out.push('}');
    }

    fn format_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::VarDecl {
                mutable,
                name,
                ty,
                init,
                ..
            } => {
                if *mutable {
                    self.out.push_str("mut ");
                }
                self.push_sym(*name);
                if let Some(t) = ty {
                    self.out.push_str(": ");
                    self.format_type_expr(t);
                }
                self.out.push_str(" := ");
                self.format_expr(init, 0);
            }
            Stmt::TupleDecl { bindings, init, .. } => {
                self.out.push('(');
                for (i, b) in bindings.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    if b.mutable {
                        self.out.push_str("mut ");
                    }
                    self.push_sym(b.name);
                }
                self.out.push_str(") := ");
                self.format_expr(init, 0);
            }
            Stmt::Return { value, .. } => {
                self.out.push_str("return");
                if let Some(v) = value {
                    self.out.push(' ');
                    self.format_expr(v, 0);
                }
            }
            Stmt::Break { .. } => self.out.push_str("break"),
            Stmt::Continue { .. } => self.out.push_str("continue"),
            Stmt::While { cond, body, .. } => {
                self.out.push_str("while ");
                self.format_expr(cond, 0);
                self.out.push(' ');
                self.format_block(body);
            }
            Stmt::Loop { body, .. } => {
                self.out.push_str("loop ");
                self.format_block(body);
            }
            Stmt::For {
                var_name,
                iter,
                body,
                ..
            } => {
                self.out.push_str("for ");
                self.push_sym(*var_name);
                self.out.push_str(" in ");
                self.format_expr(iter, 0);
                self.out.push(' ');
                self.format_block(body);
            }
            Stmt::Expr { expr, .. } => self.format_expr(expr, 0),
            Stmt::FnDecl { decl, .. } => self.format_fn(decl),
        }
    }

    fn format_expr(&mut self, expr: &Expr, parent_prec: u8) {
        let prec = expr_prec(expr);
        let needs_parens = prec < parent_prec && parent_prec > 0;
        if needs_parens {
            self.out.push('(');
        }
        match &expr.kind {
            ExprKind::Literal(lit) => self.format_literal(lit),
            ExprKind::Var(s) => self.push_sym(*s),
            ExprKind::StringInterp(parts) => {
                self.out.push('"');
                for p in parts {
                    match p {
                        InterpPart::Literal(s) => self.push_escaped_str(s),
                        InterpPart::Expr(e) => {
                            self.out.push_str("\\(");
                            self.format_expr(e, 0);
                            self.out.push(')');
                        }
                    }
                }
                self.out.push('"');
            }
            ExprKind::Unary { op, expr: inner } => {
                match op {
                    UnaryOp::Neg => self.out.push('-'),
                    UnaryOp::Not => self.out.push('!'),
                    UnaryOp::Ref => self.out.push('&'),
                    UnaryOp::RefMut => self.out.push_str("&mut "),
                    UnaryOp::Deref => self.out.push('*'),
                }
                self.format_expr(inner, 9);
            }
            ExprKind::Cast { expr: inner, ty } => {
                self.format_expr(inner, 8);
                self.out.push_str(" as ");
                self.format_type_expr(ty);
            }
            ExprKind::Try(inner) => {
                self.format_expr(inner, 10);
                self.out.push('?');
            }
            ExprKind::Binary { op, lhs, rhs } => {
                let p = bin_prec(*op);
                self.format_expr(lhs, p);
                self.out.push_str(match op {
                    BinaryOp::Add => " + ",
                    BinaryOp::Sub => " - ",
                    BinaryOp::Mul => " * ",
                    BinaryOp::Div => " / ",
                    BinaryOp::Rem => " % ",
                    BinaryOp::Eq => " == ",
                    BinaryOp::Ne => " != ",
                    BinaryOp::Lt => " < ",
                    BinaryOp::Le => " <= ",
                    BinaryOp::Gt => " > ",
                    BinaryOp::Ge => " >= ",
                    BinaryOp::And => " && ",
                    BinaryOp::Or => " || ",
                    BinaryOp::Range => "..",
                    BinaryOp::RangeInclusive => "..=",
                });
                self.format_expr(rhs, p + 1);
            }
            ExprKind::Assign { op, target, value } => {
                self.format_expr(target, 0);
                self.out.push_str(match op {
                    AssignOp::Assign => " = ",
                    AssignOp::AddAssign => " += ",
                    AssignOp::SubAssign => " -= ",
                    AssignOp::MulAssign => " *= ",
                    AssignOp::DivAssign => " /= ",
                    AssignOp::RemAssign => " %= ",
                });
                self.format_expr(value, 0);
            }
            ExprKind::Pipe { lhs, rhs } => {
                self.format_expr(lhs, 1);
                self.out.push('\n');
                self.indent += 1;
                self.push_indent();
                self.out.push_str("|> ");
                self.format_expr(rhs, 2);
                self.indent -= 1;
            }
            ExprKind::Call { callee, args } => {
                self.format_expr(callee, 10);
                self.out.push('(');
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_expr(a, 0);
                }
                self.out.push(')');
            }
            ExprKind::FieldAccess { object, field, .. } => {
                self.format_expr(object, 10);
                self.out.push('.');
                self.push_sym(*field);
            }
            ExprKind::Index { target, index } => {
                self.format_expr(target, 10);
                self.out.push('[');
                self.format_expr(index, 0);
                self.out.push(']');
            }
            ExprKind::TupleIndex { target, index, .. } => {
                self.format_expr(target, 10);
                self.out.push('.');
                self.out.push_str(&index.to_string());
            }
            ExprKind::ArrayLit(elems) => {
                self.out.push('[');
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_expr(e, 0);
                }
                self.out.push(']');
            }
            ExprKind::SetLit(elems) => {
                self.out.push_str("#{");
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_expr(e, 0);
                }
                self.out.push('}');
            }
            ExprKind::MapLit(pairs) => {
                if pairs.is_empty() {
                    self.out.push_str("{:}");
                } else {
                    self.out.push('{');
                    for (i, (k, v)) in pairs.iter().enumerate() {
                        if i > 0 {
                            self.out.push_str(", ");
                        }
                        self.format_expr(k, 0);
                        self.out.push_str(": ");
                        self.format_expr(v, 0);
                    }
                    self.out.push('}');
                }
            }
            ExprKind::TupleLit(elems) => {
                self.out.push('(');
                for (i, e) in elems.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_expr(e, 0);
                }
                if elems.len() == 1 {
                    self.out.push(',');
                }
                self.out.push(')');
            }
            ExprKind::StructLit { name, fields, .. } => {
                self.push_sym(*name);
                self.out.push_str(" { ");
                for (i, f) in fields.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.push_sym(f.name);
                    self.out.push_str(": ");
                    self.format_expr(&f.value, 0);
                }
                self.out.push_str(" }");
            }
            ExprKind::Closure { params, body } => {
                if params.len() == 1 && params[0].ty.is_none() {
                    self.push_sym(params[0].name);
                } else {
                    self.out.push('(');
                    for (i, p) in params.iter().enumerate() {
                        if i > 0 {
                            self.out.push_str(", ");
                        }
                        self.push_sym(p.name);
                        if let Some(t) = &p.ty {
                            self.out.push_str(": ");
                            self.format_type_expr(t);
                        }
                    }
                    self.out.push(')');
                }
                self.out.push_str(" => ");
                self.format_expr(body, 0);
            }
            ExprKind::If {
                cond,
                then_block,
                else_branch,
            } => {
                self.out.push_str("if ");
                self.format_expr(cond, 0);
                self.out.push(' ');
                self.format_block(then_block);
                if let Some(eb) = else_branch {
                    self.out.push_str(" else ");
                    match eb {
                        ElseBranch::Block(b) => self.format_block(b),
                        ElseBranch::If(e) => self.format_expr(e, 0),
                    }
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.out.push_str("match ");
                self.format_expr(scrutinee, 0);
                self.out.push_str(" {\n");
                self.indent += 1;
                for arm in arms {
                    self.push_indent();
                    self.format_pattern(&arm.pattern);
                    self.out.push_str(" => ");
                    self.format_expr(&arm.body, 0);
                    self.out.push_str(",\n");
                }
                self.indent -= 1;
                self.push_indent();
                self.out.push('}');
            }
            ExprKind::IfLet {
                pattern,
                expr: scrut,
                then_block,
                else_branch,
            } => {
                self.out.push_str("if let ");
                self.format_pattern(pattern);
                self.out.push_str(" = ");
                self.format_expr(scrut, 0);
                self.out.push(' ');
                self.format_block(then_block);
                if let Some(eb) = else_branch {
                    self.out.push_str(" else ");
                    match eb {
                        ElseBranch::Block(b) => self.format_block(b),
                        ElseBranch::If(e) => self.format_expr(e, 0),
                    }
                }
            }
            ExprKind::Block(b) => self.format_block(b),
            ExprKind::Unsafe(b) => {
                self.out.push_str("unsafe ");
                self.format_block(b);
            }
            ExprKind::Async(b) => {
                self.out.push_str("async ");
                self.format_block(b);
            }
            ExprKind::Await(inner) => {
                self.out.push_str("await ");
                self.format_expr(inner, 9);
            }
        }
        if needs_parens {
            self.out.push(')');
        }
    }

    fn format_pattern(&mut self, pat: &Pattern) {
        match pat {
            Pattern::Wildcard(_) => self.out.push('_'),
            Pattern::Literal(l, _) => self.format_literal(l),
            Pattern::Binding { name, .. } => self.push_sym(*name),
            Pattern::Constructor { name, bindings, .. } => {
                self.push_sym(*name);
                self.out.push('(');
                for (i, b) in bindings.iter().enumerate() {
                    if i > 0 {
                        self.out.push_str(", ");
                    }
                    self.format_pattern(b);
                }
                self.out.push(')');
            }
            Pattern::EnumVariant {
                enum_name,
                variant,
                bindings,
                ..
            } => {
                self.push_sym(*enum_name);
                self.out.push('.');
                self.push_sym(*variant);
                if !bindings.is_empty() {
                    self.out.push('(');
                    for (i, b) in bindings.iter().enumerate() {
                        if i > 0 {
                            self.out.push_str(", ");
                        }
                        self.format_pattern(b);
                    }
                    self.out.push(')');
                }
            }
        }
    }

    fn format_literal(&mut self, lit: &Literal) {
        match lit {
            Literal::Int(i) => self.out.push_str(&i.to_string()),
            Literal::Float(f) => {
                let s = f.to_string();
                self.out.push_str(&s);
                if !s.contains('.') && !s.contains('e') && !s.contains('E') {
                    self.out.push_str(".0");
                }
            }
            Literal::Bool(b) => self.out.push_str(if *b { "true" } else { "false" }),
            Literal::Char(c) => {
                self.out.push('\'');
                self.push_escaped_char(*c);
                self.out.push('\'');
            }
            Literal::String(s) => {
                self.out.push('"');
                self.push_escaped_str(s);
                self.out.push('"');
            }
            Literal::Unit => self.out.push_str("()"),
        }
    }

    fn push_escaped_str(&mut self, s: &str) {
        for ch in s.chars() {
            match ch {
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                '\\' => self.out.push_str("\\\\"),
                '"' => self.out.push_str("\\\""),
                '\0' => self.out.push_str("\\0"),
                c => self.out.push(c),
            }
        }
    }

    fn push_escaped_char(&mut self, ch: char) {
        match ch {
            '\n' => self.out.push_str("\\n"),
            '\r' => self.out.push_str("\\r"),
            '\t' => self.out.push_str("\\t"),
            '\\' => self.out.push_str("\\\\"),
            '\'' => self.out.push_str("\\'"),
            '\0' => self.out.push_str("\\0"),
            c => self.out.push(c),
        }
    }
}

fn item_span(item: &Item) -> Span {
    match item {
        Item::Function(f) => f.span,
        Item::Struct(s) => s.span,
        Item::Enum(e) => e.span,
        Item::Impl(i) => i.span,
        Item::Trait(t) => t.span,
        Item::Import(i) => i.span,
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::VarDecl { span, .. }
        | Stmt::TupleDecl { span, .. }
        | Stmt::Return { span, .. }
        | Stmt::Break { span, .. }
        | Stmt::Continue { span, .. }
        | Stmt::While { span, .. }
        | Stmt::Loop { span, .. }
        | Stmt::For { span, .. }
        | Stmt::FnDecl { span, .. }
        | Stmt::Expr { span, .. } => *span,
    }
}

fn bin_prec(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Or => 2,
        BinaryOp::And => 3,
        BinaryOp::Eq | BinaryOp::Ne => 4,
        BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => 5,
        BinaryOp::Range | BinaryOp::RangeInclusive => 6,
        BinaryOp::Add | BinaryOp::Sub => 7,
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => 8,
    }
}

fn expr_prec(expr: &Expr) -> u8 {
    match &expr.kind {
        ExprKind::Assign { .. } => 0,
        ExprKind::Pipe { .. } => 1,
        ExprKind::Binary { op, .. } => bin_prec(*op),
        ExprKind::Unary { .. } => 9,
        ExprKind::Cast { .. } => 8,
        _ => 10,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::driver::check_source;

    #[test]
    fn formats_nested_structs_enums_comments_and_is_idempotent() {
        let raw = r#"// top comment
struct User {
    name: String
    age: Int
}

enum Status {
    Pending
    Failed(msg: String)
}

fn main() {
    /* block */
    u := User { name: "Ada", age: 30 }
    msg := "Hello, \(u.name)!"
    x := (1 + 2) * 3
    print(msg)
    print(x)
}
"#;
        let first = format_source(raw).expect("valid source formats");
        let second = format_source(&first).expect("idempotent second pass");
        assert_eq!(first, second, "formatter must be idempotent");
        assert!(first.contains("// top comment"));
        assert!(first.contains("/* block */"));
        assert!(first.contains("\"Hello, \\(u.name)!\""));
        assert!(first.contains("(1 + 2) * 3"));
        check_source("formatted.swan", &first).expect("formatted output typechecks");
    }

    #[test]
    fn rejects_malformed_source() {
        let err = format_source("main() { x := }").expect_err("malformed source must fail");
        assert!(err.contains("error["));
    }
}
