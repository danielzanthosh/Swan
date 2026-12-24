use crate::ast::*;
use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::lexer::{Token, TokenKind};
use crate::source::{Span, StringInterner, Symbol};

type GenericParamsWithBounds = (Vec<Symbol>, Vec<(Symbol, Symbol)>);

pub fn parse(
    tokens: &[Token],
    interner: &mut StringInterner,
    diags: &mut DiagnosticBag,
) -> Program {
    parse_with_id_start(tokens, interner, diags, 0).0
}

pub fn parse_with_id_start(
    tokens: &[Token],
    interner: &mut StringInterner,
    diags: &mut DiagnosticBag,
    start_id: u32,
) -> (Program, u32) {
    let self_sym = interner.intern("self");
    let mut parser = Parser {
        tokens,
        pos: 0,
        next_id: start_id,
        self_sym,
        diags,
        depth: 0,
    };
    let prog = parser.parse_program();
    (prog, parser.next_id)
}

const MAX_NESTING_DEPTH: usize = 128;

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    next_id: u32,
    self_sym: Symbol,
    diags: &'a mut DiagnosticBag,
    depth: usize,
}

impl TypeExpr {
    pub fn span(&self) -> Span {
        match self {
            TypeExpr::Named { span, .. }
            | TypeExpr::Array { span, .. }
            | TypeExpr::Tuple { span, .. }
            | TypeExpr::Function { span, .. }
            | TypeExpr::Unit { span }
            | TypeExpr::Ref { span, .. } => *span,
        }
    }
}

impl<'a> Parser<'a> {
    fn enter_depth(&mut self, span: Span) -> bool {
        self.depth += 1;
        if self.depth > MAX_NESTING_DEPTH {
            self.depth -= 1;
            self.diags.push(Diagnostic::error(
                "E0105",
                format!("maximum nesting depth exceeded (limit {MAX_NESTING_DEPTH})"),
                span,
            ));
            false
        } else {
            true
        }
    }

    fn exit_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn alloc_id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        id
    }

    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("non-empty token stream"))
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_n(&self, n: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + n)
            .map(|t| &t.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn skip_seps(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Semi) {
            self.bump();
        }
    }

    fn at_sep(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Semi)
    }

    fn expect(&mut self, expected: &TokenKind, msg: &str) -> Option<Token> {
        if self.peek_kind() == expected {
            Some(self.bump())
        } else {
            self.diags
                .push(Diagnostic::error("E0100", msg, self.peek().span));
            None
        }
    }

    fn expect_ident(&mut self, msg: &str) -> Option<(Symbol, Span)> {
        if let TokenKind::Ident(sym) = *self.peek_kind() {
            let tok = self.bump();
            Some((sym, tok.span))
        } else {
            self.diags
                .push(Diagnostic::error("E0100", msg, self.peek().span));
            None
        }
    }

    fn synchronize_top_level(&mut self) {
        while !matches!(self.peek_kind(), TokenKind::Eof) {
            if matches!(self.peek_kind(), TokenKind::RBrace) {
                self.bump();
                break;
            }
            if matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Semi) {
                self.bump();
                break;
            }
            self.bump();
        }
    }

    fn synchronize_stmt(&mut self) {
        while !matches!(
            self.peek_kind(),
            TokenKind::Newline | TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
        ) {
            self.bump();
        }
    }

    fn parse_program(&mut self) -> Program {
        let mut items = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::Eof) {
            let is_pub = if *self.peek_kind() == TokenKind::Pub {
                self.bump();
                true
            } else {
                false
            };
            let item = match self.peek_kind() {
                TokenKind::Import => self.parse_import_decl().map(Item::Import),
                TokenKind::Struct => self.parse_struct_decl(is_pub).map(Item::Struct),
                TokenKind::Enum => self.parse_enum_decl(is_pub).map(Item::Enum),
                TokenKind::Trait => self.parse_trait_decl(is_pub).map(Item::Trait),
                TokenKind::Impl => self.parse_impl_block().map(Item::Impl),
                _ => self.parse_fn_decl(false, is_pub).map(Item::Function),
            };
            if let Some(it) = item {
                items.push(it);
            } else {
                self.synchronize_top_level();
            }
            self.skip_seps();
        }
        Program { items }
    }

    fn parse_generic_params(&mut self) -> Option<Vec<Symbol>> {
        self.parse_generic_params_with_bounds().map(|(p, _)| p)
    }

    fn parse_generic_params_with_bounds(&mut self) -> Option<GenericParamsWithBounds> {
        if *self.peek_kind() != TokenKind::Lt {
            return Some((Vec::new(), Vec::new()));
        }
        self.bump(); // <
        let mut params = Vec::new();
        let mut bounds = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::Gt | TokenKind::Eof) {
            let (name, _) = self.expect_ident("expected generic type parameter name")?;
            params.push(name);
            if *self.peek_kind() == TokenKind::Colon {
                self.bump(); // :
                let (tr, _) = self.expect_ident("expected trait name after `:`")?;
                bounds.push((name, tr));
                while *self.peek_kind() == TokenKind::Plus {
                    self.bump();
                    let (tr2, _) = self.expect_ident("expected trait name after `+`")?;
                    bounds.push((name, tr2));
                }
            }
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::Gt, "expected `>` after generic parameters")?;
        Some((params, bounds))
    }

    fn parse_import_decl(&mut self) -> Option<ImportDecl> {
        let start = self.bump().span; // import
        let mut path = Vec::new();
        let (first, mut end) = self.expect_ident("expected module name after `import`")?;
        path.push(first);
        while *self.peek_kind() == TokenKind::Slash {
            self.bump();
            let (seg, seg_sp) = self.expect_ident("expected module segment after `/`")?;
            path.push(seg);
            end = seg_sp;
        }
        let alias = if *self.peek_kind() == TokenKind::As {
            self.bump();
            let (al, al_sp) = self.expect_ident("expected alias after `as`")?;
            end = al_sp;
            Some(al)
        } else {
            None
        };
        Some(ImportDecl {
            id: self.alloc_id(),
            path,
            alias,
            span: start.merge(end),
            items: Vec::new(),
        })
    }

    fn parse_struct_decl(&mut self, is_pub: bool) -> Option<StructDecl> {
        let start = self.bump().span; // struct
        let (name, name_span) = self.expect_ident("expected struct name")?;
        let generic_params = self.parse_generic_params()?;
        self.expect(&TokenKind::LBrace, "expected `{` after struct name")?;
        let mut fields = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let (fname, fspan) = self.expect_ident("expected field name")?;
            self.expect(&TokenKind::Colon, "expected `:` after field name")?;
            let ty = self.parse_type_expr()?;
            let end_span = ty.span();
            fields.push(FieldDecl {
                id: self.alloc_id(),
                name: fname,
                name_span: fspan,
                ty,
                span: fspan.merge(end_span),
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_seps();
        }
        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close struct")?;
        Some(StructDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            name_span,
            generic_params,
            fields,
            span: start.merge(rbrace.span),
        })
    }

    fn parse_enum_decl(&mut self, is_pub: bool) -> Option<EnumDecl> {
        let start = self.bump().span; // enum
        let (name, name_span) = self.expect_ident("expected enum name")?;
        let generic_params = self.parse_generic_params()?;
        self.expect(&TokenKind::LBrace, "expected `{` after enum name")?;
        let mut variants = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let (vname, vspan) = self.expect_ident("expected enum variant name")?;
            let mut end_span = vspan;
            let mut fields = Vec::new();
            if *self.peek_kind() == TokenKind::LParen {
                self.bump();
                if *self.peek_kind() != TokenKind::RParen {
                    loop {
                        let (fname, fstart, ty) = if matches!(self.peek_kind(), TokenKind::Ident(_))
                            && *self.peek_n(1) == TokenKind::Colon
                        {
                            let (fnm, fsp) = self.expect_ident("expected field name")?;
                            self.bump(); // :
                            let ty = self.parse_type_expr()?;
                            (Some(fnm), fsp, ty)
                        } else {
                            let sp = self.peek().span;
                            let ty = self.parse_type_expr()?;
                            (None, sp, ty)
                        };
                        let fend = ty.span();
                        fields.push(VariantField {
                            name: fname,
                            ty,
                            span: fstart.merge(fend),
                        });
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                            if *self.peek_kind() == TokenKind::RParen {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                end_span = self
                    .expect(&TokenKind::RParen, "expected `)` after variant fields")?
                    .span;
            }
            variants.push(VariantDecl {
                id: self.alloc_id(),
                name: vname,
                name_span: vspan,
                fields,
                span: vspan.merge(end_span),
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_seps();
        }
        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close enum")?;
        Some(EnumDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            name_span,
            generic_params,
            variants,
            span: start.merge(rbrace.span),
        })
    }

    fn parse_trait_decl(&mut self, is_pub: bool) -> Option<TraitDecl> {
        let start = self.bump().span; // trait
        let (name, name_span) = self.expect_ident("expected trait name")?;
        self.expect(&TokenKind::LBrace, "expected `{` after trait name")?;
        let mut methods = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            self.expect(
                &TokenKind::Fn,
                "expected `fn` before trait method declaration",
            )?;
            let (mname, mspan) = self.expect_ident("expected method name in trait")?;
            self.expect(&TokenKind::LParen, "expected `(` after trait method name")?;
            let params = self.parse_param_list(true)?;
            let ret_type = if *self.peek_kind() == TokenKind::Arrow {
                self.bump();
                Some(self.parse_type_expr()?)
            } else {
                None
            };
            let end_span = ret_type.as_ref().map(|t| t.span()).unwrap_or(mspan);
            methods.push(TraitMethodSig {
                id: self.alloc_id(),
                name: mname,
                name_span: mspan,
                params,
                ret_type,
                span: mspan.merge(end_span),
            });
            self.skip_seps();
        }
        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close trait")?;
        Some(TraitDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            name_span,
            methods,
            span: start.merge(rbrace.span),
        })
    }

    fn parse_impl_block(&mut self) -> Option<ImplBlock> {
        let start = self.bump().span; // impl
        let (first_name, first_span) = self.expect_ident("expected type name after `impl`")?;
        let (trait_name, trait_span, target, target_span) = if *self.peek_kind() == TokenKind::For {
            self.bump(); // for
            let (t, ts) = self.expect_ident("expected target type name after `for`")?;
            (Some(first_name), Some(first_span), t, ts)
        } else {
            (None, None, first_name, first_span)
        };
        let generic_params = self.parse_generic_params()?;
        self.expect(&TokenKind::LBrace, "expected `{` after impl target")?;
        let mut methods = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let is_pub = if *self.peek_kind() == TokenKind::Pub {
                self.bump();
                true
            } else {
                false
            };
            if let Some(m) = self.parse_fn_decl(true, is_pub) {
                methods.push(m);
            } else {
                self.synchronize_top_level();
            }
            self.skip_seps();
        }
        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close impl block")?;
        Some(ImplBlock {
            id: self.alloc_id(),
            trait_name,
            trait_span,
            target,
            target_span,
            generic_params,
            methods,
            span: start.merge(rbrace.span),
        })
    }

    fn parse_fn_decl(&mut self, in_impl: bool, is_pub: bool) -> Option<FnDecl> {
        self.expect(&TokenKind::Fn, "expected `fn` before function declaration")?;
        let (name, name_span) = self.expect_ident("expected function name")?;
        let (generic_params, generic_bounds) = self.parse_generic_params_with_bounds()?;
        self.expect(&TokenKind::LParen, "expected `(` after function name")?;
        let params = self.parse_param_list(in_impl)?;

        let return_type = if *self.peek_kind() == TokenKind::Arrow {
            self.bump();
            Some(self.parse_type_expr()?)
        } else {
            None
        };

        let body = self.parse_block()?;
        let span = name_span.merge(body.span);
        Some(FnDecl {
            id: self.alloc_id(),
            is_pub,
            name,
            name_span,
            generic_params,
            generic_bounds,
            params,
            return_type,
            body,
            span,
        })
    }

    fn parse_param_list(&mut self, in_impl: bool) -> Option<Vec<Param>> {
        let mut params = Vec::new();
        if *self.peek_kind() != TokenKind::RParen {
            loop {
                if in_impl
                    && params.is_empty()
                    && ((*self.peek_kind() == TokenKind::Ident(self.self_sym)
                        && !matches!(self.peek_n(1), TokenKind::Colon))
                        || (*self.peek_kind() == TokenKind::Mut
                            && *self.peek_n(1) == TokenKind::Ident(self.self_sym)))
                {
                    let mut start_sp = self.peek().span;
                    let mutable = if *self.peek_kind() == TokenKind::Mut {
                        start_sp = self.bump().span;
                        true
                    } else {
                        false
                    };
                    let self_tok = self.bump();
                    params.push(Param {
                        id: self.alloc_id(),
                        is_self: true,
                        mutable,
                        mode: ParamMode::Borrow,
                        name: self.self_sym,
                        ty: None,
                        span: start_sp.merge(self_tok.span),
                    });
                } else {
                    let mut p_start = self.peek().span;
                    let (mode, mutable) = if *self.peek_kind() == TokenKind::Own {
                        p_start = self.bump().span;
                        (ParamMode::Own, false)
                    } else if *self.peek_kind() == TokenKind::Mut {
                        p_start = self.bump().span;
                        (ParamMode::Mut, true)
                    } else {
                        (ParamMode::Borrow, false)
                    };
                    let (p_name, p_span) = self.expect_ident("expected parameter name")?;
                    self.expect(&TokenKind::Colon, "expected `:` after parameter name")?;
                    let ty = self.parse_type_expr()?;
                    let end_span = ty.span();
                    params.push(Param {
                        id: self.alloc_id(),
                        is_self: false,
                        mutable,
                        mode,
                        name: p_name,
                        ty: Some(ty),
                        span: p_start.merge(p_span).merge(end_span),
                    });
                }
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                    if *self.peek_kind() == TokenKind::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "expected `)` after parameter list")?;
        Some(params)
    }

    fn parse_type_expr(&mut self) -> Option<TypeExpr> {
        if !self.enter_depth(self.peek().span) {
            return None;
        }
        let result = self.parse_type_expr_inner();
        self.exit_depth();
        result
    }

    fn parse_type_expr_inner(&mut self) -> Option<TypeExpr> {
        if *self.peek_kind() == TokenKind::Amp {
            let start = self.bump().span;
            let mutable = if *self.peek_kind() == TokenKind::Mut {
                self.bump();
                true
            } else {
                false
            };
            let inner = self.parse_type_expr()?;
            let span = start.merge(inner.span());
            return Some(TypeExpr::Ref {
                mutable,
                inner: Box::new(inner),
                span,
            });
        }
        if *self.peek_kind() == TokenKind::LBracket {
            let start = self.bump().span;
            let elem = self.parse_type_expr()?;
            let end = self
                .expect(
                    &TokenKind::RBracket,
                    "expected `]` after array element type",
                )?
                .span;
            return Some(TypeExpr::Array {
                elem: Box::new(elem),
                span: start.merge(end),
            });
        }
        if *self.peek_kind() == TokenKind::LParen {
            let start = self.bump().span;
            if *self.peek_kind() == TokenKind::RParen {
                let end = self.bump().span;
                if *self.peek_kind() == TokenKind::Arrow {
                    self.bump();
                    let ret = self.parse_type_expr()?;
                    let full = start.merge(ret.span());
                    return Some(TypeExpr::Function {
                        params: Vec::new(),
                        ret: Box::new(ret),
                        span: full,
                    });
                }
                return Some(TypeExpr::Unit {
                    span: start.merge(end),
                });
            }
            let first = self.parse_type_expr()?;
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
                let mut elems = vec![first];
                while *self.peek_kind() != TokenKind::RParen && *self.peek_kind() != TokenKind::Eof
                {
                    elems.push(self.parse_type_expr()?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let end = self
                    .expect(&TokenKind::RParen, "expected `)` after tuple/function type")?
                    .span;
                if *self.peek_kind() == TokenKind::Arrow {
                    self.bump();
                    let ret = self.parse_type_expr()?;
                    let full = start.merge(ret.span());
                    return Some(TypeExpr::Function {
                        params: elems,
                        ret: Box::new(ret),
                        span: full,
                    });
                }
                return Some(TypeExpr::Tuple {
                    elems,
                    span: start.merge(end),
                });
            }
            self.expect(&TokenKind::RParen, "expected `)` in type")?;
            if *self.peek_kind() == TokenKind::Arrow {
                self.bump();
                let ret = self.parse_type_expr()?;
                let full = start.merge(ret.span());
                return Some(TypeExpr::Function {
                    params: vec![first],
                    ret: Box::new(ret),
                    span: full,
                });
            }
            return Some(first);
        }
        let (name, span) = self.expect_ident("expected type name")?;
        let mut type_args = Vec::new();
        let mut full_span = span;
        if *self.peek_kind() == TokenKind::Lt {
            self.bump();
            while !matches!(self.peek_kind(), TokenKind::Gt | TokenKind::Eof) {
                type_args.push(self.parse_type_expr()?);
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            let gt = self.expect(&TokenKind::Gt, "expected `>` after generic type arguments")?;
            full_span = span.merge(gt.span);
        }
        Some(TypeExpr::Named {
            name,
            type_args,
            span: full_span,
        })
    }

    fn is_map_lit(&self) -> bool {
        if *self.peek_kind() != TokenKind::LBrace {
            return false;
        }
        let mut idx = self.pos + 1;
        while self
            .tokens
            .get(idx)
            .is_some_and(|t| t.kind == TokenKind::Newline)
        {
            idx += 1;
        }
        let Some(first) = self.tokens.get(idx) else {
            return false;
        };
        if first.kind == TokenKind::Colon
            && self
                .tokens
                .get(idx + 1)
                .is_some_and(|t| t.kind == TokenKind::RBrace)
        {
            return true;
        }
        let is_simple_key = matches!(
            first.kind,
            TokenKind::StringLit(_)
                | TokenKind::IntLit(_)
                | TokenKind::FloatLit(_)
                | TokenKind::CharLit(_)
                | TokenKind::True
                | TokenKind::False
        );
        if is_simple_key
            && self
                .tokens
                .get(idx + 1)
                .is_some_and(|t| t.kind == TokenKind::Colon)
        {
            return true;
        }
        if matches!(first.kind, TokenKind::Ident(_))
            && self
                .tokens
                .get(idx + 1)
                .is_some_and(|t| t.kind == TokenKind::Colon)
        {
            // Distinguish `{ key: val }` from `{ name: Type := val }`
            let mut j = idx + 2;
            while let Some(t) = self.tokens.get(j) {
                match t.kind {
                    TokenKind::ColonEq => return false,
                    TokenKind::Comma | TokenKind::RBrace | TokenKind::Newline | TokenKind::Eof => {
                        return true;
                    }
                    _ => j += 1,
                }
            }
        }
        false
    }

    fn parse_map_lit(&mut self) -> Option<Expr> {
        let start = self.bump().span; // '{'
        self.skip_seps();
        let mut pairs = Vec::new();
        if *self.peek_kind() == TokenKind::Colon {
            self.bump();
            self.skip_seps();
            let end = self.expect(&TokenKind::RBrace, "expected `}` in map literal")?;
            return Some(Expr {
                id: self.alloc_id(),
                kind: ExprKind::MapLit(pairs),
                span: start.merge(end.span),
            });
        }
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let k = self.parse_expr(true)?;
            self.expect(&TokenKind::Colon, "expected `:` after map key")?;
            let v = self.parse_expr(true)?;
            pairs.push((k, v));
            self.skip_seps();
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
                self.skip_seps();
            } else {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace, "expected `}` to close map literal")?;
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::MapLit(pairs),
            span: start.merge(end.span),
        })
    }

    fn parse_set_lit(&mut self) -> Option<Expr> {
        let start = self.bump().span; // '#'
        self.bump(); // '{'
        self.skip_seps();
        let mut elems = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let e = self.parse_expr(true)?;
            elems.push(e);
            self.skip_seps();
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
                self.skip_seps();
            } else {
                break;
            }
        }
        let end = self.expect(&TokenKind::RBrace, "expected `}` to close set literal")?;
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::SetLit(elems),
            span: start.merge(end.span),
        })
    }

    fn parse_block(&mut self) -> Option<Block> {
        let lbrace = self.expect(&TokenKind::LBrace, "expected `{` to start block")?;
        if !self.enter_depth(lbrace.span) {
            return None;
        }
        let result = self.parse_block_contents(lbrace);
        self.exit_depth();
        result
    }

    fn parse_block_contents(&mut self, lbrace: Token) -> Option<Block> {
        let mut stmts = Vec::new();
        let mut tail: Option<Box<Expr>> = None;

        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let mut had_explicit_semi = false;
            match self.parse_stmt_or_expr() {
                Some((item, semi)) => {
                    had_explicit_semi = semi;
                    match item {
                        StmtOrTail::Stmt(s) => stmts.push(s),
                        StmtOrTail::Expr(e) => {
                            if !had_explicit_semi
                                && matches!(
                                    self.peek_kind(),
                                    TokenKind::RBrace | TokenKind::Newline
                                )
                            {
                                let mut look = self.pos;
                                while matches!(
                                    self.tokens.get(look).map(|t| &t.kind),
                                    Some(TokenKind::Newline)
                                ) {
                                    look += 1;
                                }
                                if matches!(
                                    self.tokens.get(look).map(|t| &t.kind),
                                    Some(TokenKind::RBrace)
                                ) {
                                    tail = Some(Box::new(e));
                                } else {
                                    let span = e.span;
                                    stmts.push(Stmt::Expr {
                                        id: self.alloc_id(),
                                        expr: e,
                                        span,
                                    });
                                }
                            } else {
                                let span = e.span;
                                stmts.push(Stmt::Expr {
                                    id: self.alloc_id(),
                                    expr: e,
                                    span,
                                });
                            }
                        }
                    }
                }
                None => {
                    self.synchronize_stmt();
                }
            }

            if *self.peek_kind() == TokenKind::RBrace {
                break;
            }
            if !had_explicit_semi && !self.at_sep() {
                self.diags.push(Diagnostic::error(
                    "E0101",
                    "expected newline or `;` after statement",
                    self.peek().span,
                ));
                self.synchronize_stmt();
            }
            self.skip_seps();
        }

        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close block")?;
        Some(Block {
            id: self.alloc_id(),
            stmts,
            tail,
            span: lbrace.span.merge(rbrace.span),
        })
    }

    fn parse_stmt_or_expr(&mut self) -> Option<(StmtOrTail, bool)> {
        let stmt = match self.peek_kind() {
            TokenKind::Mut => Some(StmtOrTail::Stmt(self.parse_var_decl()?)),
            TokenKind::Ident(_)
                if matches!(self.peek_n(1), TokenKind::ColonEq | TokenKind::Colon) =>
            {
                Some(StmtOrTail::Stmt(self.parse_var_decl()?))
            }
            TokenKind::LParen if self.is_tuple_decl() => {
                Some(StmtOrTail::Stmt(self.parse_tuple_decl()?))
            }
            TokenKind::Return => Some(StmtOrTail::Stmt(self.parse_return_stmt()?)),
            TokenKind::Break => Some(StmtOrTail::Stmt(self.parse_break_stmt()?)),
            TokenKind::Continue => Some(StmtOrTail::Stmt(self.parse_continue_stmt()?)),
            TokenKind::While => Some(StmtOrTail::Stmt(self.parse_while_stmt()?)),
            TokenKind::Loop => Some(StmtOrTail::Stmt(self.parse_loop_stmt()?)),
            TokenKind::For => Some(StmtOrTail::Stmt(self.parse_for_stmt()?)),
            TokenKind::Fn => {
                let decl = self.parse_fn_decl(false, false)?;
                let span = decl.span;
                Some(StmtOrTail::Stmt(Stmt::FnDecl {
                    decl: Box::new(decl),
                    span,
                }))
            }
            _ => Some(StmtOrTail::Expr(self.parse_expr(true)?)),
        }?;

        let has_semi = *self.peek_kind() == TokenKind::Semi;
        if has_semi {
            self.bump();
        }
        Some((stmt, has_semi))
    }

    fn parse_var_decl(&mut self) -> Option<Stmt> {
        let mut start_span = self.peek().span;
        let mutable = if *self.peek_kind() == TokenKind::Mut {
            start_span = self.bump().span;
            true
        } else {
            false
        };

        let (name, name_span) = self.expect_ident("expected variable name")?;
        let ty = if *self.peek_kind() == TokenKind::Colon {
            self.bump();
            Some(self.parse_type_expr()?)
        } else {
            None
        };

        self.expect(&TokenKind::ColonEq, "expected `:=` in variable declaration")?;
        let init = self.parse_expr(true)?;
        let span = start_span.merge(init.span);

        Some(Stmt::VarDecl {
            id: self.alloc_id(),
            mutable,
            name,
            name_span,
            ty,
            init,
            span,
        })
    }

    fn is_tuple_decl(&self) -> bool {
        if *self.peek_kind() != TokenKind::LParen {
            return false;
        }
        let mut depth = 0usize;
        let mut idx = self.pos;
        while idx < self.tokens.len() {
            match &self.tokens[idx].kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return self
                            .tokens
                            .get(idx + 1)
                            .is_some_and(|t| t.kind == TokenKind::ColonEq);
                    }
                }
                TokenKind::Eof => return false,
                _ => {}
            }
            idx += 1;
        }
        false
    }

    fn parse_tuple_decl(&mut self) -> Option<Stmt> {
        let start = self.bump().span; // '('
        let mut bindings = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
            let mut bspan = self.peek().span;
            let mutable = if *self.peek_kind() == TokenKind::Mut {
                bspan = self.bump().span;
                true
            } else {
                false
            };
            let (name, nspan) =
                self.expect_ident("expected variable name in tuple destructuring")?;
            bindings.push(TupleBinding {
                id: self.alloc_id(),
                mutable,
                name,
                span: bspan.merge(nspan),
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::RParen, "expected `)` in tuple destructuring")?;
        self.expect(&TokenKind::ColonEq, "expected `:=` in tuple destructuring")?;
        let init = self.parse_expr(true)?;
        let span = start.merge(init.span);
        Some(Stmt::TupleDecl {
            id: self.alloc_id(),
            bindings,
            init,
            span,
        })
    }

    fn parse_return_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span;
        let value = if matches!(
            self.peek_kind(),
            TokenKind::Newline | TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
        ) {
            None
        } else {
            Some(self.parse_expr(true)?)
        };
        let end = value.as_ref().map(|e| e.span).unwrap_or(start);
        Some(Stmt::Return {
            id: self.alloc_id(),
            value,
            span: start.merge(end),
        })
    }

    fn parse_break_stmt(&mut self) -> Option<Stmt> {
        let span = self.bump().span;
        Some(Stmt::Break {
            id: self.alloc_id(),
            span,
        })
    }

    fn parse_continue_stmt(&mut self) -> Option<Stmt> {
        let span = self.bump().span;
        Some(Stmt::Continue {
            id: self.alloc_id(),
            span,
        })
    }

    fn parse_while_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span;
        let cond = self.parse_expr(false)?;
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(Stmt::While {
            id: self.alloc_id(),
            cond,
            body,
            span,
        })
    }

    fn parse_loop_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span;
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(Stmt::Loop {
            id: self.alloc_id(),
            body,
            span,
        })
    }

    fn parse_for_stmt(&mut self) -> Option<Stmt> {
        let start = self.bump().span;
        let (var_name, var_span) = self.expect_ident("expected loop variable name after `for`")?;
        self.expect(&TokenKind::In, "expected `in` after loop variable")?;
        let iter = self.parse_expr(false)?;
        let body = self.parse_block()?;
        let span = start.merge(body.span);
        Some(Stmt::For {
            id: self.alloc_id(),
            var_id: self.alloc_id(),
            var_name,
            var_span,
            iter,
            body,
            span,
        })
    }

    fn parse_expr(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        self.parse_assign(allow_struct_lit)
    }

    fn parse_assign(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        if !self.enter_depth(self.peek().span) {
            return None;
        }
        let result = self.parse_assign_inner(allow_struct_lit);
        self.exit_depth();
        result
    }

    fn parse_assign_inner(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let lhs = self.parse_pipe(allow_struct_lit)?;
        let op = match self.peek_kind() {
            TokenKind::Eq => AssignOp::Assign,
            TokenKind::PlusEq => AssignOp::AddAssign,
            TokenKind::MinusEq => AssignOp::SubAssign,
            TokenKind::StarEq => AssignOp::MulAssign,
            TokenKind::SlashEq => AssignOp::DivAssign,
            TokenKind::PercentEq => AssignOp::RemAssign,
            _ => return Some(lhs),
        };
        self.bump();
        let rhs = self.parse_assign(allow_struct_lit)?;
        let span = lhs.span.merge(rhs.span);
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Assign {
                op,
                target: Box::new(lhs),
                value: Box::new(rhs),
            },
            span,
        })
    }

    fn parse_pipe(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut lhs = self.parse_or(allow_struct_lit)?;
        while *self.peek_kind() == TokenKind::PipeGt {
            self.bump();
            let rhs = self.parse_or(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Pipe {
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_or(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut lhs = self.parse_and(allow_struct_lit)?;
        while *self.peek_kind() == TokenKind::OrOr {
            self.bump();
            let rhs = self.parse_and(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Binary {
                    op: BinaryOp::Or,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_and(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut lhs = self.parse_eq(allow_struct_lit)?;
        while *self.peek_kind() == TokenKind::AndAnd {
            self.bump();
            let rhs = self.parse_eq(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Binary {
                    op: BinaryOp::And,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_eq(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let lhs = self.parse_cmp(allow_struct_lit)?;
        let op = match self.peek_kind() {
            TokenKind::EqEq => BinaryOp::Eq,
            TokenKind::BangEq => BinaryOp::Ne,
            _ => return Some(lhs),
        };
        self.bump();
        let rhs = self.parse_cmp(allow_struct_lit)?;
        if matches!(self.peek_kind(), TokenKind::EqEq | TokenKind::BangEq) {
            self.diags.push(Diagnostic::error(
                "E0102",
                "chained equality operators are not allowed; use parentheses or `&&`",
                self.peek().span,
            ));
        }
        let span = lhs.span.merge(rhs.span);
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        })
    }

    fn parse_cmp(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let lhs = self.parse_range(allow_struct_lit)?;
        let op = match self.peek_kind() {
            TokenKind::Lt => BinaryOp::Lt,
            TokenKind::LtEq => BinaryOp::Le,
            TokenKind::Gt => BinaryOp::Gt,
            TokenKind::GtEq => BinaryOp::Ge,
            _ => return Some(lhs),
        };
        self.bump();
        let rhs = self.parse_range(allow_struct_lit)?;
        if matches!(
            self.peek_kind(),
            TokenKind::Lt | TokenKind::LtEq | TokenKind::Gt | TokenKind::GtEq
        ) {
            self.diags.push(Diagnostic::error(
                "E0102",
                "chained comparison operators are not allowed; use `&&`",
                self.peek().span,
            ));
        }
        let span = lhs.span.merge(rhs.span);
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        })
    }

    fn parse_range(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let lhs = self.parse_add(allow_struct_lit)?;
        let op = match self.peek_kind() {
            TokenKind::DotDot => BinaryOp::Range,
            TokenKind::DotDotEq => BinaryOp::RangeInclusive,
            _ => return Some(lhs),
        };
        self.bump();
        let rhs = self.parse_add(allow_struct_lit)?;
        let span = lhs.span.merge(rhs.span);
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            },
            span,
        })
    }

    fn parse_add(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut lhs = self.parse_mul(allow_struct_lit)?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinaryOp::Add,
                TokenKind::Minus => BinaryOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_mul(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_mul(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut lhs = self.parse_cast(allow_struct_lit)?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinaryOp::Mul,
                TokenKind::Slash => BinaryOp::Div,
                TokenKind::Percent => BinaryOp::Rem,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_cast(allow_struct_lit)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Binary {
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(rhs),
                },
                span,
            };
        }
        Some(lhs)
    }

    fn parse_cast(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut expr = self.parse_unary(allow_struct_lit)?;
        while *self.peek_kind() == TokenKind::As {
            self.bump();
            let ty = self.parse_type_expr()?;
            let span = expr.span.merge(ty.span());
            expr = Expr {
                id: self.alloc_id(),
                kind: ExprKind::Cast {
                    expr: Box::new(expr),
                    ty,
                },
                span,
            };
        }
        Some(expr)
    }

    fn parse_unary(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let (start, op) = match self.peek_kind() {
            TokenKind::Bang => (self.bump().span, UnaryOp::Not),
            TokenKind::Minus => (self.bump().span, UnaryOp::Neg),
            TokenKind::Star => (self.bump().span, UnaryOp::Deref),
            TokenKind::Amp => {
                let st = self.bump().span;
                let op = if *self.peek_kind() == TokenKind::Mut {
                    self.bump();
                    UnaryOp::RefMut
                } else {
                    UnaryOp::Ref
                };
                (st, op)
            }
            _ => return self.parse_postfix(allow_struct_lit),
        };
        if !self.enter_depth(start) {
            return None;
        }
        let inner = self.parse_unary(allow_struct_lit);
        self.exit_depth();
        let expr = inner?;
        let span = start.merge(expr.span);
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Unary {
                op,
                expr: Box::new(expr),
            },
            span,
        })
    }

    fn parse_postfix(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let mut expr = self.parse_primary(allow_struct_lit)?;
        loop {
            match self.peek_kind() {
                TokenKind::LParen => {
                    self.bump();
                    let mut args = Vec::new();
                    if *self.peek_kind() != TokenKind::RParen {
                        loop {
                            args.push(self.parse_expr(true)?);
                            if *self.peek_kind() == TokenKind::Comma {
                                self.bump();
                                if *self.peek_kind() == TokenKind::RParen {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    let rparen =
                        self.expect(&TokenKind::RParen, "expected `)` after call arguments")?;
                    let span = expr.span.merge(rparen.span);
                    expr = Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Call {
                            callee: Box::new(expr),
                            args,
                        },
                        span,
                    };
                }
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.parse_expr(true)?;
                    let rbr = self.expect(&TokenKind::RBracket, "expected `]` after index")?;
                    let span = expr.span.merge(rbr.span);
                    expr = Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Index {
                            target: Box::new(expr),
                            index: Box::new(index),
                        },
                        span,
                    };
                }
                TokenKind::Dot => {
                    self.bump();
                    if let TokenKind::IntLit(idx) = *self.peek_kind() {
                        let idx_tok = self.bump();
                        let span = expr.span.merge(idx_tok.span);
                        if idx < 0 {
                            self.diags.push(Diagnostic::error(
                                "E0100",
                                "tuple index must be non-negative",
                                idx_tok.span,
                            ));
                        }
                        expr = Expr {
                            id: self.alloc_id(),
                            kind: ExprKind::TupleIndex {
                                target: Box::new(expr),
                                index: idx.max(0) as usize,
                                index_span: idx_tok.span,
                            },
                            span,
                        };
                    } else {
                        let (field, field_span) =
                            self.expect_ident("expected field or method name")?;
                        let span = expr.span.merge(field_span);
                        expr = Expr {
                            id: self.alloc_id(),
                            kind: ExprKind::FieldAccess {
                                object: Box::new(expr),
                                field,
                                field_span,
                            },
                            span,
                        };
                    }
                }
                TokenKind::Question => {
                    let qspan = self.bump().span;
                    let span = expr.span.merge(qspan);
                    expr = Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Try(Box::new(expr)),
                        span,
                    };
                }
                _ => break,
            }
        }
        Some(expr)
    }

    fn parse_primary(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::IntLit(v) => {
                self.bump();
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Int(v)),
                    span: tok.span,
                })
            }
            TokenKind::FloatLit(v) => {
                self.bump();
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Float(v)),
                    span: tok.span,
                })
            }
            TokenKind::True => {
                self.bump();
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Bool(true)),
                    span: tok.span,
                })
            }
            TokenKind::False => {
                self.bump();
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Bool(false)),
                    span: tok.span,
                })
            }
            TokenKind::CharLit(c) => {
                self.bump();
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::Char(c)),
                    span: tok.span,
                })
            }
            TokenKind::StringLit(s) => {
                self.bump();
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Literal(Literal::String(s)),
                    span: tok.span,
                })
            }
            TokenKind::StringStart(_) => self.parse_string_interp(),
            TokenKind::Ident(sym) => {
                if *self.peek_n(1) == TokenKind::FatArrow {
                    self.bump(); // ident
                    self.bump(); // =>
                    let body = self.parse_expr(allow_struct_lit)?;
                    let span = tok.span.merge(body.span);
                    Some(Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Closure {
                            params: vec![ClosureParam {
                                id: self.alloc_id(),
                                name: sym,
                                ty: None,
                                span: tok.span,
                            }],
                            body: Box::new(body),
                        },
                        span,
                    })
                } else if allow_struct_lit && *self.peek_n(1) == TokenKind::LBrace {
                    self.parse_struct_lit(sym, tok.span)
                } else {
                    self.bump();
                    Some(Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Var(sym),
                        span: tok.span,
                    })
                }
            }
            TokenKind::LBracket => {
                let start = self.bump().span;
                let mut elems = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RBracket | TokenKind::Eof) {
                    elems.push(self.parse_expr(true)?);
                    if *self.peek_kind() == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let end = self
                    .expect(&TokenKind::RBracket, "expected `]` after array elements")?
                    .span;
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::ArrayLit(elems),
                    span: start.merge(end),
                })
            }
            TokenKind::LParen => {
                if self.is_paren_closure() {
                    return self.parse_paren_closure(allow_struct_lit);
                }
                let start = self.bump().span;
                if *self.peek_kind() == TokenKind::RParen {
                    let end = self.bump().span;
                    return Some(Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::Literal(Literal::Unit),
                        span: start.merge(end),
                    });
                }
                let inner = self.parse_expr(true)?;
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                    let mut elems = vec![inner];
                    while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                        elems.push(self.parse_expr(true)?);
                        if *self.peek_kind() == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    let end = self
                        .expect(&TokenKind::RParen, "expected `)` after tuple elements")?
                        .span;
                    return Some(Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::TupleLit(elems),
                        span: start.merge(end),
                    });
                }
                self.expect(&TokenKind::RParen, "expected `)` after expression")?;
                Some(inner)
            }
            TokenKind::If => self.parse_if_expr(),
            TokenKind::Match => self.parse_match_expr(),
            TokenKind::Unsafe => {
                let start = self.bump().span;
                let block = self.parse_block()?;
                let span = start.merge(block.span);
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Unsafe(block),
                    span,
                })
            }
            TokenKind::Async => {
                let start = self.bump().span;
                let block = self.parse_block()?;
                let span = start.merge(block.span);
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Async(block),
                    span,
                })
            }
            TokenKind::Await => {
                let start = self.bump().span;
                let inner = self.parse_unary(true)?;
                let span = start.merge(inner.span);
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Await(Box::new(inner)),
                    span,
                })
            }
            TokenKind::Hash if matches!(self.peek_n(1), TokenKind::LBrace) => self.parse_set_lit(),
            TokenKind::LBrace if self.is_map_lit() => self.parse_map_lit(),
            TokenKind::LBrace => {
                let block = self.parse_block()?;
                let span = block.span;
                Some(Expr {
                    id: self.alloc_id(),
                    kind: ExprKind::Block(block),
                    span,
                })
            }
            _ => {
                self.diags
                    .push(Diagnostic::error("E0103", "expected expression", tok.span));
                None
            }
        }
    }

    fn is_paren_closure(&self) -> bool {
        let mut depth = 0usize;
        let mut idx = self.pos;
        while let Some(tok) = self.tokens.get(idx) {
            match tok.kind {
                TokenKind::LParen => depth += 1,
                TokenKind::RParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return matches!(
                            self.tokens.get(idx + 1).map(|t| &t.kind),
                            Some(TokenKind::FatArrow)
                        );
                    }
                }
                TokenKind::Eof => return false,
                _ => {}
            }
            idx += 1;
        }
        false
    }

    fn parse_paren_closure(&mut self, allow_struct_lit: bool) -> Option<Expr> {
        let start = self.bump().span; // (
        let mut params = Vec::new();
        if *self.peek_kind() != TokenKind::RParen {
            loop {
                let (name, nspan) = self.expect_ident("expected closure parameter name")?;
                let ty = if *self.peek_kind() == TokenKind::Colon {
                    self.bump();
                    Some(self.parse_type_expr()?)
                } else {
                    None
                };
                let pspan = ty.as_ref().map(|t| nspan.merge(t.span())).unwrap_or(nspan);
                params.push(ClosureParam {
                    id: self.alloc_id(),
                    name,
                    ty,
                    span: pspan,
                });
                if *self.peek_kind() == TokenKind::Comma {
                    self.bump();
                    if *self.peek_kind() == TokenKind::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(&TokenKind::RParen, "expected `)` after closure parameters")?;
        self.expect(&TokenKind::FatArrow, "expected `=>` in closure")?;
        let body = self.parse_expr(allow_struct_lit)?;
        let span = start.merge(body.span);
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Closure {
                params,
                body: Box::new(body),
            },
            span,
        })
    }

    fn parse_struct_lit(&mut self, name: Symbol, name_span: Span) -> Option<Expr> {
        self.bump(); // ident
        self.bump(); // {
        let mut fields = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let (fname, fspan) = self.expect_ident("expected field name in struct literal")?;
            self.expect(&TokenKind::Colon, "expected `:` after field name")?;
            let value = self.parse_expr(true)?;
            let f_full_span = fspan.merge(value.span);
            fields.push(FieldInit {
                name: fname,
                name_span: fspan,
                value,
                span: f_full_span,
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_seps();
        }
        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close struct literal")?;
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::StructLit {
                name,
                name_span,
                type_args: Vec::new(),
                fields,
            },
            span: name_span.merge(rbrace.span),
        })
    }

    fn parse_match_expr(&mut self) -> Option<Expr> {
        let start = self.bump().span; // match
        let scrutinee = self.parse_expr(false)?;
        self.expect(&TokenKind::LBrace, "expected `{` after match scrutinee")?;
        let mut arms = Vec::new();
        self.skip_seps();
        while !matches!(self.peek_kind(), TokenKind::RBrace | TokenKind::Eof) {
            let pattern = self.parse_pattern()?;
            let p_span = pattern_span(&pattern);
            self.expect(&TokenKind::FatArrow, "expected `=>` after match pattern")?;
            let body = self.parse_expr(true)?;
            let arm_span = p_span.merge(body.span);
            arms.push(MatchArm {
                pattern,
                body,
                span: arm_span,
            });
            if *self.peek_kind() == TokenKind::Comma {
                self.bump();
            }
            self.skip_seps();
        }
        let rbrace = self.expect(&TokenKind::RBrace, "expected `}` to close match")?;
        Some(Expr {
            id: self.alloc_id(),
            kind: ExprKind::Match {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: start.merge(rbrace.span),
        })
    }

    fn parse_pattern(&mut self) -> Option<Pattern> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::IntLit(v) => {
                self.bump();
                Some(Pattern::Literal(Literal::Int(v), tok.span))
            }
            TokenKind::FloatLit(v) => {
                self.bump();
                Some(Pattern::Literal(Literal::Float(v), tok.span))
            }
            TokenKind::True => {
                self.bump();
                Some(Pattern::Literal(Literal::Bool(true), tok.span))
            }
            TokenKind::False => {
                self.bump();
                Some(Pattern::Literal(Literal::Bool(false), tok.span))
            }
            TokenKind::CharLit(c) => {
                self.bump();
                Some(Pattern::Literal(Literal::Char(c), tok.span))
            }
            TokenKind::StringLit(s) => {
                self.bump();
                Some(Pattern::Literal(Literal::String(s), tok.span))
            }
            TokenKind::Ident(sym) => {
                self.bump();
                if *self.peek_kind() == TokenKind::Dot {
                    self.bump();
                    let (variant, variant_span) =
                        self.expect_ident("expected enum variant name after `.`")?;
                    let mut end_span = variant_span;
                    let mut bindings = Vec::new();
                    if *self.peek_kind() == TokenKind::LParen {
                        self.bump();
                        if *self.peek_kind() != TokenKind::RParen {
                            loop {
                                bindings.push(self.parse_pattern()?);
                                if *self.peek_kind() == TokenKind::Comma {
                                    self.bump();
                                    if *self.peek_kind() == TokenKind::RParen {
                                        break;
                                    }
                                } else {
                                    break;
                                }
                            }
                        }
                        end_span = self
                            .expect(&TokenKind::RParen, "expected `)` after variant pattern")?
                            .span;
                    }
                    Some(Pattern::EnumVariant {
                        id: self.alloc_id(),
                        enum_name: sym,
                        enum_span: tok.span,
                        variant,
                        variant_span,
                        bindings,
                        span: tok.span.merge(end_span),
                    })
                } else if *self.peek_kind() == TokenKind::LParen {
                    self.bump();
                    let mut bindings = Vec::new();
                    if *self.peek_kind() != TokenKind::RParen {
                        loop {
                            bindings.push(self.parse_pattern()?);
                            if *self.peek_kind() == TokenKind::Comma {
                                self.bump();
                                if *self.peek_kind() == TokenKind::RParen {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    let end_span = self
                        .expect(&TokenKind::RParen, "expected `)` after constructor pattern")?
                        .span;
                    Some(Pattern::Constructor {
                        id: self.alloc_id(),
                        name: sym,
                        name_span: tok.span,
                        bindings,
                        span: tok.span.merge(end_span),
                    })
                } else {
                    Some(Pattern::Binding {
                        id: self.alloc_id(),
                        name: sym,
                        span: tok.span,
                    })
                }
            }
            _ => {
                self.diags
                    .push(Diagnostic::error("E0105", "expected pattern", tok.span));
                None
            }
        }
    }

    fn parse_string_interp(&mut self) -> Option<Expr> {
        let mut parts = Vec::new();
        let start_tok = self.bump();
        let start_span = start_tok.span;
        if let TokenKind::StringStart(s) = start_tok.kind
            && !s.is_empty()
        {
            parts.push(InterpPart::Literal(s));
        }

        loop {
            let expr = self.parse_expr(true)?;
            parts.push(InterpPart::Expr(expr));
            match self.peek_kind().clone() {
                TokenKind::StringMid(s) => {
                    self.bump();
                    if !s.is_empty() {
                        parts.push(InterpPart::Literal(s));
                    }
                }
                TokenKind::StringEnd(s) => {
                    let end_span = self.bump().span;
                    if !s.is_empty() {
                        parts.push(InterpPart::Literal(s));
                    }
                    return Some(Expr {
                        id: self.alloc_id(),
                        kind: ExprKind::StringInterp(parts),
                        span: start_span.merge(end_span),
                    });
                }
                _ => {
                    self.diags.push(Diagnostic::error(
                        "E0104",
                        "expected closing string interpolation",
                        self.peek().span,
                    ));
                    return None;
                }
            }
        }
    }

    fn parse_if_expr(&mut self) -> Option<Expr> {
        let start = self.bump().span;
        let is_let = if *self.peek_kind() == TokenKind::Let {
            self.bump();
            true
        } else {
            false
        };
        let (pattern, cond_or_scrut) = if is_let {
            let pat = self.parse_pattern()?;
            if matches!(self.peek_kind(), TokenKind::Eq | TokenKind::ColonEq) {
                self.bump();
            } else {
                self.diags.push(Diagnostic::error(
                    "E0100",
                    "expected `=` or `:=` after pattern in `if let`",
                    self.peek().span,
                ));
                return None;
            }
            let e = self.parse_expr(false)?;
            (Some(pat), e)
        } else {
            (None, self.parse_expr(false)?)
        };
        let then_block = self.parse_block()?;
        let mut end = then_block.span;

        let mut look = self.pos;
        while matches!(
            self.tokens.get(look).map(|t| &t.kind),
            Some(TokenKind::Newline)
        ) {
            look += 1;
        }
        let else_branch = if matches!(
            self.tokens.get(look).map(|t| &t.kind),
            Some(TokenKind::Else)
        ) {
            self.pos = look;
            self.bump();
            if *self.peek_kind() == TokenKind::If {
                let else_if = self.parse_if_expr()?;
                end = else_if.span;
                Some(ElseBranch::If(Box::new(else_if)))
            } else {
                let else_block = self.parse_block()?;
                end = else_block.span;
                Some(ElseBranch::Block(else_block))
            }
        } else {
            None
        };

        let kind = if let Some(pat) = pattern {
            ExprKind::IfLet {
                pattern: pat,
                expr: Box::new(cond_or_scrut),
                then_block,
                else_branch,
            }
        } else {
            ExprKind::If {
                cond: Box::new(cond_or_scrut),
                then_block,
                else_branch,
            }
        };
        Some(Expr {
            id: self.alloc_id(),
            kind,
            span: start.merge(end),
        })
    }
}

fn pattern_span(p: &Pattern) -> Span {
    match p {
        Pattern::Wildcard(s)
        | Pattern::Literal(_, s)
        | Pattern::Binding { span: s, .. }
        | Pattern::Constructor { span: s, .. }
        | Pattern::EnumVariant { span: s, .. } => *s,
    }
}

enum StmtOrTail {
    Stmt(Stmt),
    Expr(Expr),
}

pub const MAX_AST_DEPTH: usize = 128;

pub fn ast_max_depth(program: &Program) -> (usize, Option<Span>) {
    #[derive(Copy, Clone)]
    enum Node<'a> {
        Item(&'a Item),
        Expr(&'a Expr),
        Stmt(&'a Stmt),
        Block(&'a Block),
        Type(&'a TypeExpr),
        Pattern(&'a Pattern),
    }

    let mut stack: Vec<(Node<'_>, usize)> =
        program.items.iter().map(|i| (Node::Item(i), 1)).collect();
    let mut max_depth = 0usize;
    let mut max_span: Option<Span> = None;

    while let Some((node, depth)) = stack.pop() {
        let span = match node {
            Node::Item(Item::Function(f)) => f.span,
            Node::Item(Item::Struct(s)) => s.span,
            Node::Item(Item::Enum(e)) => e.span,
            Node::Item(Item::Impl(i)) => i.span,
            Node::Item(Item::Trait(t)) => t.span,
            Node::Item(Item::Import(i)) => i.span,
            Node::Expr(e) => e.span,
            Node::Stmt(Stmt::VarDecl { span, .. }) => *span,
            Node::Stmt(Stmt::TupleDecl { span, .. }) => *span,
            Node::Stmt(Stmt::Return { span, .. }) => *span,
            Node::Stmt(Stmt::Break { span, .. }) => *span,
            Node::Stmt(Stmt::Continue { span, .. }) => *span,
            Node::Stmt(Stmt::While { span, .. }) => *span,
            Node::Stmt(Stmt::Loop { span, .. }) => *span,
            Node::Stmt(Stmt::For { span, .. }) => *span,
            Node::Stmt(Stmt::Expr { span, .. }) => *span,
            Node::Stmt(Stmt::FnDecl { span, .. }) => *span,
            Node::Block(b) => b.span,
            Node::Type(t) => t.span(),
            Node::Pattern(Pattern::Wildcard(s)) => *s,
            Node::Pattern(Pattern::Literal(_, s)) => *s,
            Node::Pattern(Pattern::Binding { span, .. }) => *span,
            Node::Pattern(Pattern::EnumVariant { span, .. }) => *span,
            Node::Pattern(Pattern::Constructor { span, .. }) => *span,
        };
        if depth > max_depth {
            max_depth = depth;
            max_span = Some(span);
        }

        match node {
            Node::Item(Item::Function(f)) => {
                for p in &f.params {
                    if let Some(t) = &p.ty {
                        stack.push((Node::Type(t), depth + 1));
                    }
                }
                if let Some(t) = &f.return_type {
                    stack.push((Node::Type(t), depth + 1));
                }
                stack.push((Node::Block(&f.body), depth + 1));
            }
            Node::Item(Item::Struct(s)) => {
                for f in &s.fields {
                    stack.push((Node::Type(&f.ty), depth + 1));
                }
            }
            Node::Item(Item::Enum(e)) => {
                for v in &e.variants {
                    for vf in &v.fields {
                        stack.push((Node::Type(&vf.ty), depth + 1));
                    }
                }
            }
            Node::Item(Item::Impl(i)) => {
                for m in &i.methods {
                    for p in &m.params {
                        if let Some(t) = &p.ty {
                            stack.push((Node::Type(t), depth + 1));
                        }
                    }
                    if let Some(t) = &m.return_type {
                        stack.push((Node::Type(t), depth + 1));
                    }
                    stack.push((Node::Block(&m.body), depth + 1));
                }
            }
            Node::Item(Item::Trait(t)) => {
                for m in &t.methods {
                    for p in &m.params {
                        if let Some(ty) = &p.ty {
                            stack.push((Node::Type(ty), depth + 1));
                        }
                    }
                    if let Some(ty) = &m.ret_type {
                        stack.push((Node::Type(ty), depth + 1));
                    }
                }
            }
            Node::Item(Item::Import(i)) => {
                for it in &i.items {
                    stack.push((Node::Item(it), depth + 1));
                }
            }
            Node::Expr(e) => match &e.kind {
                ExprKind::Literal(_) | ExprKind::Var(_) => {}
                ExprKind::StringInterp(parts) => {
                    for part in parts {
                        if let InterpPart::Expr(inner) = part {
                            stack.push((Node::Expr(inner), depth + 1));
                        }
                    }
                }
                ExprKind::Unary { expr: inner, .. }
                | ExprKind::Cast { expr: inner, .. }
                | ExprKind::Try(inner)
                | ExprKind::Await(inner) => {
                    stack.push((Node::Expr(inner), depth + 1));
                }
                ExprKind::Binary { lhs, rhs, .. } | ExprKind::Pipe { lhs, rhs } => {
                    stack.push((Node::Expr(lhs), depth + 1));
                    stack.push((Node::Expr(rhs), depth + 1));
                }
                ExprKind::Assign { target, value, .. } => {
                    stack.push((Node::Expr(target), depth + 1));
                    stack.push((Node::Expr(value), depth + 1));
                }
                ExprKind::Call { callee, args } => {
                    stack.push((Node::Expr(callee), depth + 1));
                    for a in args {
                        stack.push((Node::Expr(a), depth + 1));
                    }
                }
                ExprKind::Closure { params, body } => {
                    for p in params {
                        if let Some(t) = &p.ty {
                            stack.push((Node::Type(t), depth + 1));
                        }
                    }
                    stack.push((Node::Expr(body), depth + 1));
                }
                ExprKind::FieldAccess { object, .. }
                | ExprKind::TupleIndex { target: object, .. } => {
                    stack.push((Node::Expr(object), depth + 1));
                }
                ExprKind::Index { target, index } => {
                    stack.push((Node::Expr(target), depth + 1));
                    stack.push((Node::Expr(index), depth + 1));
                }
                ExprKind::ArrayLit(elems) | ExprKind::TupleLit(elems) | ExprKind::SetLit(elems) => {
                    for e in elems {
                        stack.push((Node::Expr(e), depth + 1));
                    }
                }
                ExprKind::MapLit(pairs) => {
                    for (k, v) in pairs {
                        stack.push((Node::Expr(k), depth + 1));
                        stack.push((Node::Expr(v), depth + 1));
                    }
                }
                ExprKind::StructLit {
                    type_args, fields, ..
                } => {
                    for t in type_args {
                        stack.push((Node::Type(t), depth + 1));
                    }
                    for f in fields {
                        stack.push((Node::Expr(&f.value), depth + 1));
                    }
                }
                ExprKind::Match { scrutinee, arms } => {
                    stack.push((Node::Expr(scrutinee), depth + 1));
                    for arm in arms {
                        stack.push((Node::Pattern(&arm.pattern), depth + 1));
                        stack.push((Node::Expr(&arm.body), depth + 1));
                    }
                }
                ExprKind::If {
                    cond,
                    then_block,
                    else_branch,
                } => {
                    stack.push((Node::Expr(cond), depth + 1));
                    stack.push((Node::Block(then_block), depth + 1));
                    match else_branch {
                        Some(ElseBranch::Block(b)) => stack.push((Node::Block(b), depth + 1)),
                        Some(ElseBranch::If(e)) => stack.push((Node::Expr(e), depth + 1)),
                        None => {}
                    }
                }
                ExprKind::IfLet {
                    pattern,
                    expr: inner,
                    then_block,
                    else_branch,
                    ..
                } => {
                    stack.push((Node::Pattern(pattern), depth + 1));
                    stack.push((Node::Expr(inner), depth + 1));
                    stack.push((Node::Block(then_block), depth + 1));
                    match else_branch {
                        Some(ElseBranch::Block(b)) => stack.push((Node::Block(b), depth + 1)),
                        Some(ElseBranch::If(e)) => stack.push((Node::Expr(e), depth + 1)),
                        None => {}
                    }
                }
                ExprKind::Block(b) | ExprKind::Unsafe(b) | ExprKind::Async(b) => {
                    stack.push((Node::Block(b), depth + 1));
                }
            },
            Node::Stmt(Stmt::VarDecl { ty, init, .. }) => {
                if let Some(t) = ty {
                    stack.push((Node::Type(t), depth + 1));
                }
                stack.push((Node::Expr(init), depth + 1));
            }
            Node::Stmt(Stmt::TupleDecl { init, .. }) => {
                stack.push((Node::Expr(init), depth + 1));
            }
            Node::Stmt(Stmt::Return { value: Some(e), .. }) => {
                stack.push((Node::Expr(e), depth + 1));
            }
            Node::Stmt(Stmt::Return { value: None, .. }) => {}
            Node::Stmt(Stmt::While { cond, body, .. }) => {
                stack.push((Node::Expr(cond), depth + 1));
                stack.push((Node::Block(body), depth + 1));
            }
            Node::Stmt(Stmt::Loop { body, .. }) => {
                stack.push((Node::Block(body), depth + 1));
            }
            Node::Stmt(Stmt::For { iter, body, .. }) => {
                stack.push((Node::Expr(iter), depth + 1));
                stack.push((Node::Block(body), depth + 1));
            }
            Node::Stmt(Stmt::Expr { expr, .. }) => {
                stack.push((Node::Expr(expr), depth + 1));
            }
            Node::Stmt(Stmt::FnDecl { decl, .. }) => {
                for p in &decl.params {
                    if let Some(t) = &p.ty {
                        stack.push((Node::Type(t), depth + 1));
                    }
                }
                if let Some(t) = &decl.return_type {
                    stack.push((Node::Type(t), depth + 1));
                }
                stack.push((Node::Block(&decl.body), depth + 1));
            }
            Node::Block(b) => {
                for s in &b.stmts {
                    stack.push((Node::Stmt(s), depth + 1));
                }
                if let Some(t) = &b.tail {
                    stack.push((Node::Expr(t), depth + 1));
                }
            }
            Node::Type(TypeExpr::Named { type_args, .. }) => {
                for t in type_args {
                    stack.push((Node::Type(t), depth + 1));
                }
            }
            Node::Type(TypeExpr::Array { elem, .. }) => {
                stack.push((Node::Type(elem), depth + 1));
            }
            Node::Type(TypeExpr::Tuple { elems, .. }) => {
                for t in elems {
                    stack.push((Node::Type(t), depth + 1));
                }
            }
            Node::Type(TypeExpr::Function { params, ret, .. }) => {
                for t in params {
                    stack.push((Node::Type(t), depth + 1));
                }
                stack.push((Node::Type(ret), depth + 1));
            }
            Node::Type(TypeExpr::Ref { inner, .. }) => {
                stack.push((Node::Type(inner), depth + 1));
            }
            Node::Type(TypeExpr::Unit { .. }) => {}
            Node::Pattern(Pattern::EnumVariant { bindings, .. })
            | Node::Pattern(Pattern::Constructor { bindings, .. }) => {
                for b in bindings {
                    stack.push((Node::Pattern(b), depth + 1));
                }
            }
            _ => {}
        }
    }

    (max_depth, max_span)
}

mod tests {
    use super::*;
    use crate::lexer::lex;
    use crate::source::{SourceMap, StringInterner};

    #[allow(dead_code)]
    fn parse_src(src: &str) -> (Program, DiagnosticBag) {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        let prog = parse(&tokens, &mut interner, &mut diags);
        (prog, diags)
    }

    #[test]
    fn parses_factorial_program() {
        let src = r#"fn factorial(n: Int) -> Int {
    if n <= 1 {
        return 1
    }
    n * factorial(n - 1)
}

fn main() {
    result := factorial(5)
    print(result)
}
"#;
        let (prog, diags) = parse_src(src);
        assert!(!diags.has_errors(), "unexpected errors");
        let fns: Vec<_> = prog.functions().collect();
        assert_eq!(fns.len(), 2);
        assert!(fns[0].body.tail.is_some());
        assert!(fns[1].body.tail.is_some());
        assert_eq!(fns[1].body.stmts.len(), 1);
    }

    #[test]
    fn parses_struct_enum_impl_and_match() {
        let src = r#"struct User {
    name: String
    age: Int
}

impl User {
    fn greet(self) -> String {
        "Hi, \(self.name)"
    }
}

enum Status {
    Pending
    Failed(msg: String)
}

fn main() {
    u := User { name: "Ada", age: 30 }
    s := Status.Failed("timeout")
    msg := match s {
        Status.Pending => "wait",
        Status.Failed(m) => m,
    }
    print(u.greet())
    print(msg)
}
"#;
        let (prog, diags) = parse_src(src);
        assert!(!diags.has_errors());
        assert_eq!(prog.items.len(), 4);
    }

    #[test]
    fn rejects_chained_comparisons() {
        let (_prog, diags) = parse_src("main() {\n x := 1 < 2 < 3\n}");
        assert!(diags.has_errors());
    }
}
