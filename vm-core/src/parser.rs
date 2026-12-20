//! Recursive-descent Luau parser with type-annotation erasure, recursion guard, and alpha-renaming.

use std::collections::HashMap;

use crate::ast::{
    BinOp, Chunk, Expr, ExprKind, FuncBody, InterpPart, Span, Stmt, StmtKind, TableField, UnaryOp,
};
use crate::lexer::{Lexer, LuauError, Token, TokenKind};

const MAX_DEPTH: usize = 64;

fn binop_from_tok(tok: &Token) -> Option<(BinOp, u8, u8)> {
    match &tok.kind {
        TokenKind::Kw(k) => match k.as_str() {
            "or" => Some((BinOp::Or, 1, 1)),
            "and" => Some((BinOp::And, 2, 2)),
            _ => None,
        },
        TokenKind::Op(o) => match o.as_str() {
            "<" => Some((BinOp::Lt, 3, 3)),
            ">" => Some((BinOp::Gt, 3, 3)),
            "<=" => Some((BinOp::Le, 3, 3)),
            ">=" => Some((BinOp::Ge, 3, 3)),
            "~=" => Some((BinOp::Ne, 3, 3)),
            "==" => Some((BinOp::Eq, 3, 3)),
            ".." => Some((BinOp::Concat, 5, 4)),
            "+" => Some((BinOp::Add, 6, 6)),
            "-" => Some((BinOp::Sub, 6, 6)),
            "*" => Some((BinOp::Mul, 7, 7)),
            "/" => Some((BinOp::Div, 7, 7)),
            "//" => Some((BinOp::IDiv, 7, 7)),
            "%" => Some((BinOp::Mod, 7, 7)),
            "^" => Some((BinOp::Pow, 10, 9)),
            _ => None,
        },
        _ => None,
    }
}

fn compound_op(tok: &Token) -> Option<BinOp> {
    if let TokenKind::Op(o) = &tok.kind {
        match o.as_str() {
            "+=" => Some(BinOp::Add),
            "-=" => Some(BinOp::Sub),
            "*=" => Some(BinOp::Mul),
            "/=" => Some(BinOp::Div),
            "//=" => Some(BinOp::IDiv),
            "%=" => Some(BinOp::Mod),
            "^=" => Some(BinOp::Pow),
            "..=" => Some(BinOp::Concat),
            _ => None,
        }
    } else {
        None
    }
}

fn is_block_end(tok: &Token) -> bool {
    matches!(
        &tok.kind,
        TokenKind::Kw(k) if matches!(k.as_str(), "end" | "else" | "elseif" | "until")
    )
}

fn is_lvalue(expr: &Expr) -> bool {
    matches!(
        expr.kind,
        ExprKind::Name { .. } | ExprKind::Field { .. } | ExprKind::Index { .. }
    )
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn new(tokens: Vec<Token>) -> Self {
        Self {
            tokens,
            pos: 0,
            depth: 0,
        }
    }

    fn enter(&mut self) -> Result<(), LuauError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            let t = self.cur();
            return Err(LuauError::new("maximum syntax nesting depth exceeded", t.line, t.col));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn cur(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek(&self, offset: usize) -> &Token {
        self.tokens
            .get(self.pos + offset)
            .unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn advance(&mut self) -> Token {
        let tok = self.cur().clone();
        if !matches!(tok.kind, TokenKind::Eof) {
            self.pos += 1;
        }
        tok
    }

    fn is_kw(&self, kw: &str, offset: usize) -> bool {
        matches!(&self.peek(offset).kind, TokenKind::Kw(k) if k == kw)
    }

    fn is_op(&self, op: &str, offset: usize) -> bool {
        matches!(&self.peek(offset).kind, TokenKind::Op(o) if o == op)
    }

    fn is_name(&self, name: Option<&str>, offset: usize) -> bool {
        match &self.peek(offset).kind {
            TokenKind::Name(n) => name.is_none_or(|expected| n == expected),
            _ => false,
        }
    }

    fn expect_kw(&mut self, kw: &str) -> Result<Token, LuauError> {
        if self.is_kw(kw, 0) {
            Ok(self.advance())
        } else {
            let t = self.cur();
            Err(LuauError::new(
                format!("expected keyword '{kw}', got {:?}", t.kind),
                t.line,
                t.col,
            ))
        }
    }

    fn expect_op(&mut self, op: &str) -> Result<Token, LuauError> {
        if self.is_op(op, 0) {
            Ok(self.advance())
        } else {
            let t = self.cur();
            Err(LuauError::new(
                format!("expected '{op}', got {:?}", t.kind),
                t.line,
                t.col,
            ))
        }
    }

    fn expect_name(&mut self) -> Result<(String, Span), LuauError> {
        let t = self.cur().clone();
        if let TokenKind::Name(s) = t.kind {
            self.advance();
            Ok((s, Span { line: t.line, col: t.col }))
        } else {
            Err(LuauError::new(
                format!("expected identifier, got {:?}", t.kind),
                t.line,
                t.col,
            ))
        }
    }

    // ---- Luau Type Annotation Skipper ----

    fn skip_generic_params(&mut self) -> Result<(), LuauError> {
        if !self.is_op("<", 0) {
            return Ok(());
        }
        let mut depth = 0usize;
        while !matches!(self.cur().kind, TokenKind::Eof) {
            if self.is_op("<", 0) {
                depth += 1;
                self.advance();
            } else if self.is_op(">", 0) {
                depth -= 1;
                self.advance();
                if depth == 0 {
                    return Ok(());
                }
            } else {
                self.advance();
            }
        }
        let t = self.cur();
        Err(LuauError::new("unclosed generic type parameter list", t.line, t.col))
    }

    fn skip_type(&mut self) -> Result<(), LuauError> {
        self.enter()?;
        while self.is_op("|", 0) || self.is_op("&", 0) {
            self.advance();
        }
        let res = (|| {
            self.skip_simple_type()?;
            while self.is_op("|", 0) || self.is_op("&", 0) {
                self.advance();
                self.skip_simple_type()?;
            }
            Ok(())
        })();
        self.leave();
        res
    }

    fn skip_simple_type(&mut self) -> Result<(), LuauError> {
        if self.is_op("<", 0) {
            self.skip_generic_params()?;
            return self.skip_simple_type();
        }
        if self.is_op("(", 0) {
            self.advance();
            let mut d = 1usize;
            while d > 0 && !matches!(self.cur().kind, TokenKind::Eof) {
                if self.is_op("(", 0) {
                    d += 1;
                } else if self.is_op(")", 0) {
                    d -= 1;
                }
                self.advance();
            }
            if self.is_op("->", 0) {
                self.advance();
                self.skip_type()?;
            }
        } else if self.is_op("{", 0) {
            self.advance();
            let mut d = 1usize;
            while d > 0 && !matches!(self.cur().kind, TokenKind::Eof) {
                if self.is_op("{", 0) {
                    d += 1;
                } else if self.is_op("}", 0) {
                    d -= 1;
                }
                self.advance();
            }
        } else if self.is_name(Some("typeof"), 0) {
            self.advance();
            self.expect_op("(")?;
            let _ = self.parse_expr(1)?;
            self.expect_op(")")?;
        } else if self.is_op("...", 0) {
            self.advance();
            return self.skip_type();
        } else {
            let ok = match &self.cur().kind {
                TokenKind::Name(_) | TokenKind::Str(_) => true,
                TokenKind::Kw(k) => matches!(k.as_str(), "nil" | "true" | "false"),
                _ => false,
            };
            if !ok {
                let t = self.cur();
                return Err(LuauError::new(
                    format!("unexpected token in type annotation: {:?}", t.kind),
                    t.line,
                    t.col,
                ));
            }
            self.advance();
            while self.is_op(".", 0) {
                self.advance();
                self.expect_name()?;
            }
            if self.is_op("<", 0) {
                self.skip_generic_params()?;
            }
        }
        if self.is_op("?", 0) {
            self.advance();
        }
        Ok(())
    }

    fn maybe_skip_type_annotation(&mut self) -> Result<(), LuauError> {
        if self.is_op(":", 0) {
            self.advance();
            self.skip_type()?;
        }
        Ok(())
    }

    fn maybe_skip_return_type(&mut self) -> Result<(), LuauError> {
        if self.is_op(":", 0) {
            self.advance();
            if self.is_op("(", 0) {
                self.advance();
                let mut d = 1usize;
                while d > 0 && !matches!(self.cur().kind, TokenKind::Eof) {
                    if self.is_op("(", 0) {
                        d += 1;
                    } else if self.is_op(")", 0) {
                        d -= 1;
                    }
                    self.advance();
                }
            } else {
                self.skip_type()?;
            }
        }
        Ok(())
    }

    fn skip_type_decl(&mut self) -> Result<(), LuauError> {
        if self.is_name(Some("export"), 0) {
            self.advance();
        }
        self.expect_name()?; // type
        self.expect_name()?; // alias
        if self.is_op("<", 0) {
            self.skip_generic_params()?;
        }
        self.expect_op("=")?;
        self.skip_type()
    }

    // ---- Blocks & Statements ----

    fn parse_chunk(&mut self) -> Result<Chunk, LuauError> {
        let body = self.parse_block(true)?;
        if !matches!(self.cur().kind, TokenKind::Eof) {
            let t = self.cur();
            return Err(LuauError::new(
                format!("unexpected token {:?}", t.kind),
                t.line,
                t.col,
            ));
        }
        Ok(Chunk { body })
    }

    fn parse_block(&mut self, is_top: bool) -> Result<Vec<Stmt>, LuauError> {
        self.enter()?;
        let mut stmts = Vec::new();
        while !matches!(self.cur().kind, TokenKind::Eof) {
            if is_block_end(self.cur()) {
                if is_top {
                    let t = self.cur().clone();
                    self.leave();
                    return Err(LuauError::new(
                        format!("unexpected {:?} at top level", t.kind),
                        t.line,
                        t.col,
                    ));
                }
                break;
            }
            if self.is_op(";", 0) {
                self.advance();
                continue;
            }
            match self.parse_stmt()? {
                Some(stmt) => {
                    let is_last = matches!(
                        stmt.kind,
                        StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue
                    );
                    stmts.push(stmt);
                    if is_last {
                        if self.is_op(";", 0) {
                            self.advance();
                        }
                        break;
                    }
                }
                None => {}
            }
        }
        self.leave();
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Option<Stmt>, LuauError> {
        // Type declarations
        if self.is_name(Some("export"), 0) && self.is_name(Some("type"), 1) && self.is_name(None, 2)
        {
            self.skip_type_decl()?;
            return Ok(None);
        }
        if self.is_name(Some("type"), 0)
            && self.is_name(None, 1)
            && (self.is_op("=", 2) || self.is_op("<", 2))
        {
            self.skip_type_decl()?;
            return Ok(None);
        }

        // `continue`
        if self.is_name(Some("continue"), 0) {
            let cur_line = self.cur().line;
            let cur_col = self.cur().col;
            let nxt = self.peek(1);
            if matches!(nxt.kind, TokenKind::Eof)
                || is_block_end(nxt)
                || matches!(&nxt.kind, TokenKind::Op(o) if o == ";")
                || nxt.line > cur_line
            {
                self.advance();
                return Ok(Some(Stmt {
                    span: Span {
                        line: cur_line,
                        col: cur_col,
                    },
                    kind: StmtKind::Continue,
                }));
            }
        }

        if let TokenKind::Kw(kw) = self.cur().kind.clone() {
            let span = Span {
                line: self.cur().line,
                col: self.cur().col,
            };
            return match kw.as_str() {
                "local" => Ok(Some(self.parse_local()?)),
                "function" => Ok(Some(self.parse_func_stmt()?)),
                "if" => Ok(Some(self.parse_if_stmt()?)),
                "while" => Ok(Some(self.parse_while()?)),
                "repeat" => Ok(Some(self.parse_repeat()?)),
                "for" => Ok(Some(self.parse_for()?)),
                "do" => Ok(Some(self.parse_do()?)),
                "return" => Ok(Some(self.parse_return()?)),
                "break" => {
                    self.advance();
                    Ok(Some(Stmt {
                        span,
                        kind: StmtKind::Break,
                    }))
                }
                _ => Err(LuauError::new(
                    format!("unexpected keyword '{kw}'"),
                    span.line,
                    span.col,
                )),
            };
        }

        Ok(Some(self.parse_expr_stmt()?))
    }

    fn parse_local(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("local")?;
        let span = Span {
            line: tok.line,
            col: tok.col,
        };
        if self.is_kw("function", 0) {
            self.advance();
            let (name, _) = self.expect_name()?;
            if self.is_op("<", 0) {
                self.skip_generic_params()?;
            }
            let func = self.parse_func_body(false)?;
            return Ok(Stmt {
                span,
                kind: StmtKind::LocalFunc {
                    name,
                    func,
                    local_id: None,
                    alpha_name: None,
                },
            });
        }

        let mut names = Vec::new();
        let (first, _) = self.expect_name()?;
        names.push(first);
        self.maybe_skip_type_annotation()?;
        while self.is_op(",", 0) {
            self.advance();
            let (n, _) = self.expect_name()?;
            names.push(n);
            self.maybe_skip_type_annotation()?;
        }

        let values = if self.is_op("=", 0) {
            self.advance();
            self.parse_expr_list()?
        } else {
            Vec::new()
        };

        Ok(Stmt {
            span,
            kind: StmtKind::LocalDecl {
                names,
                values,
                local_ids: Vec::new(),
                alpha_names: Vec::new(),
            },
        })
    }

    fn parse_func_stmt(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("function")?;
        let span = Span {
            line: tok.line,
            col: tok.col,
        };
        let (first, fspan) = self.expect_name()?;
        let mut target = Expr {
            span: fspan,
            kind: ExprKind::Name {
                name: first,
                local_id: None,
                alpha_name: None,
                is_upval: false,
            },
            paren: false,
        };
        while self.is_op(".", 0) {
            self.advance();
            let (fld, flspan) = self.expect_name()?;
            target = Expr {
                span: flspan,
                kind: ExprKind::Field {
                    table: Box::new(target),
                    field: fld,
                },
                paren: false,
            };
        }
        let mut is_method = false;
        if self.is_op(":", 0) {
            self.advance();
            let (fld, flspan) = self.expect_name()?;
            target = Expr {
                span: flspan,
                kind: ExprKind::Field {
                    table: Box::new(target),
                    field: fld,
                },
                paren: false,
            };
            is_method = true;
        }
        if self.is_op("<", 0) {
            self.skip_generic_params()?;
        }
        let func = self.parse_func_body(is_method)?;
        Ok(Stmt {
            span,
            kind: StmtKind::Assign {
                targets: vec![target],
                values: vec![Expr {
                    span,
                    kind: ExprKind::Func(func),
                    paren: false,
                }],
            },
        })
    }

    fn parse_func_body(&mut self, implicit_self: bool) -> Result<FuncBody, LuauError> {
        self.expect_op("(")?;
        let mut params = Vec::new();
        if implicit_self {
            params.push("self".to_string());
        }
        let mut is_vararg = false;
        if !self.is_op(")", 0) {
            loop {
                if self.is_op("...", 0) {
                    self.advance();
                    is_vararg = true;
                    self.maybe_skip_type_annotation()?;
                    break;
                }
                let (p, _) = self.expect_name()?;
                params.push(p);
                self.maybe_skip_type_annotation()?;
                if self.is_op(",", 0) {
                    self.advance();
                } else {
                    break;
                }
            }
        }
        self.expect_op(")")?;
        self.maybe_skip_return_type()?;
        let body = self.parse_block(false)?;
        self.expect_kw("end")?;
        Ok(FuncBody {
            params,
            is_vararg,
            body,
            param_ids: Vec::new(),
            param_alphas: Vec::new(),
        })
    }

    fn parse_if_stmt(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("if")?;
        let cond = self.parse_expr(1)?;
        self.expect_kw("then")?;
        let body = self.parse_block(false)?;
        let mut branches = vec![(cond, body)];
        while self.is_kw("elseif", 0) {
            self.advance();
            let c = self.parse_expr(1)?;
            self.expect_kw("then")?;
            let b = self.parse_block(false)?;
            branches.push((c, b));
        }
        let else_body = if self.is_kw("else", 0) {
            self.advance();
            Some(self.parse_block(false)?)
        } else {
            None
        };
        self.expect_kw("end")?;
        Ok(Stmt {
            span: Span {
                line: tok.line,
                col: tok.col,
            },
            kind: StmtKind::If {
                branches,
                else_body,
            },
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("while")?;
        let cond = self.parse_expr(1)?;
        self.expect_kw("do")?;
        let body = self.parse_block(false)?;
        self.expect_kw("end")?;
        Ok(Stmt {
            span: Span {
                line: tok.line,
                col: tok.col,
            },
            kind: StmtKind::While { cond, body },
        })
    }

    fn parse_repeat(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("repeat")?;
        let body = self.parse_block(false)?;
        self.expect_kw("until")?;
        let cond = self.parse_expr(1)?;
        Ok(Stmt {
            span: Span {
                line: tok.line,
                col: tok.col,
            },
            kind: StmtKind::Repeat { body, cond },
        })
    }

    fn parse_for(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("for")?;
        let span = Span {
            line: tok.line,
            col: tok.col,
        };
        let (first, _) = self.expect_name()?;
        self.maybe_skip_type_annotation()?;
        if self.is_op("=", 0) {
            self.advance();
            let start = self.parse_expr(1)?;
            self.expect_op(",")?;
            let stop = self.parse_expr(1)?;
            let step = if self.is_op(",", 0) {
                self.advance();
                Some(self.parse_expr(1)?)
            } else {
                None
            };
            self.expect_kw("do")?;
            let body = self.parse_block(false)?;
            self.expect_kw("end")?;
            return Ok(Stmt {
                span,
                kind: StmtKind::NumericFor {
                    var: first,
                    start,
                    stop,
                    step,
                    body,
                    var_id: None,
                    var_alpha: None,
                },
            });
        }

        let mut vars = vec![first];
        while self.is_op(",", 0) {
            self.advance();
            let (v, _) = self.expect_name()?;
            vars.push(v);
            self.maybe_skip_type_annotation()?;
        }
        self.expect_kw("in")?;
        let iters = self.parse_expr_list()?;
        self.expect_kw("do")?;
        let body = self.parse_block(false)?;
        self.expect_kw("end")?;
        Ok(Stmt {
            span,
            kind: StmtKind::GenericFor {
                vars,
                iters,
                body,
                var_ids: Vec::new(),
                var_alphas: Vec::new(),
            },
        })
    }

    fn parse_do(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("do")?;
        let body = self.parse_block(false)?;
        self.expect_kw("end")?;
        Ok(Stmt {
            span: Span {
                line: tok.line,
                col: tok.col,
            },
            kind: StmtKind::Do(body),
        })
    }

    fn parse_return(&mut self) -> Result<Stmt, LuauError> {
        let tok = self.expect_kw("return")?;
        let span = Span {
            line: tok.line,
            col: tok.col,
        };
        if matches!(self.cur().kind, TokenKind::Eof) || is_block_end(self.cur()) || self.is_op(";", 0)
        {
            return Ok(Stmt {
                span,
                kind: StmtKind::Return(Vec::new()),
            });
        }
        let values = self.parse_expr_list()?;
        Ok(Stmt {
            span,
            kind: StmtKind::Return(values),
        })
    }

    fn parse_expr_stmt(&mut self) -> Result<Stmt, LuauError> {
        let expr = self.parse_suffixed_expr()?;
        let span = expr.span;

        if let Some(op) = compound_op(self.cur()) {
            let t = self.cur();
            if !is_lvalue(&expr) {
                return Err(LuauError::new(
                    "invalid target for compound assignment",
                    t.line,
                    t.col,
                ));
            }
            self.advance();
            let value = self.parse_expr(1)?;
            return Ok(Stmt {
                span,
                kind: StmtKind::CompoundAssign {
                    op,
                    target: expr,
                    value,
                },
            });
        }

        if self.is_op("=", 0) || self.is_op(",", 0) {
            if !is_lvalue(&expr) {
                return Err(LuauError::new(
                    "invalid assignment target",
                    expr.span.line,
                    expr.span.col,
                ));
            }
            let mut targets = vec![expr];
            while self.is_op(",", 0) {
                self.advance();
                let nxt = self.parse_suffixed_expr()?;
                if !is_lvalue(&nxt) {
                    return Err(LuauError::new(
                        "invalid assignment target",
                        nxt.span.line,
                        nxt.span.col,
                    ));
                }
                targets.push(nxt);
            }
            self.expect_op("=")?;
            let values = self.parse_expr_list()?;
            return Ok(Stmt {
                span,
                kind: StmtKind::Assign { targets, values },
            });
        }

        if matches!(expr.kind, ExprKind::Call { .. } | ExprKind::MethodCall { .. }) {
            return Ok(Stmt {
                span,
                kind: StmtKind::CallStmt(expr),
            });
        }

        let t = self.cur();
        Err(LuauError::new(
            format!("expected assignment or function call, got {:?}", t.kind),
            t.line,
            t.col,
        ))
    }

    // ---- Expressions ----

    fn parse_expr_list(&mut self) -> Result<Vec<Expr>, LuauError> {
        let mut exprs = vec![self.parse_expr(1)?];
        while self.is_op(",", 0) {
            self.advance();
            exprs.push(self.parse_expr(1)?);
        }
        Ok(exprs)
    }

    fn parse_expr(&mut self, min_prec: u8) -> Result<Expr, LuauError> {
        self.enter()?;
        let res = (|| {
            let mut left = self.parse_unary()?;
            loop {
                if self.is_op("::", 0) {
                    self.advance();
                    self.skip_type()?;
                    continue;
                }
                let Some((op, lprec, rprec)) = binop_from_tok(self.cur()) else {
                    break;
                };
                if lprec < min_prec {
                    break;
                }
                let tok = self.advance();
                let right = self.parse_expr(rprec)?;
                left = Expr {
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                    kind: ExprKind::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    },
                    paren: false,
                };
            }
            Ok(left)
        })();
        self.leave();
        res
    }

    fn parse_unary(&mut self) -> Result<Expr, LuauError> {
        let uop = match &self.cur().kind {
            TokenKind::Op(o) if o == "-" => Some(UnaryOp::Neg),
            TokenKind::Op(o) if o == "#" => Some(UnaryOp::Len),
            TokenKind::Kw(k) if k == "not" => Some(UnaryOp::Not),
            _ => None,
        };
        if let Some(op) = uop {
            let tok = self.advance();
            let operand = self.parse_expr(8)?;
            return Ok(Expr {
                span: Span {
                    line: tok.line,
                    col: tok.col,
                },
                kind: ExprKind::Unary {
                    op,
                    operand: Box::new(operand),
                },
                paren: false,
            });
        }
        self.parse_simple_expr()
    }

    fn parse_simple_expr(&mut self) -> Result<Expr, LuauError> {
        let tok = self.cur().clone();
        let span = Span {
            line: tok.line,
            col: tok.col,
        };
        match tok.kind {
            TokenKind::Number(v) => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Num(v),
                    paren: false,
                })
            }
            TokenKind::Str(b) | TokenKind::InterpSimple(b) => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Str(b),
                    paren: false,
                })
            }
            TokenKind::InterpBegin(_) => self.parse_interp_str(),
            TokenKind::Kw(ref k) if k == "nil" => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Nil,
                    paren: false,
                })
            }
            TokenKind::Kw(ref k) if k == "true" => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Bool(true),
                    paren: false,
                })
            }
            TokenKind::Kw(ref k) if k == "false" => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Bool(false),
                    paren: false,
                })
            }
            TokenKind::Kw(ref k) if k == "function" => {
                self.advance();
                if self.is_op("<", 0) {
                    self.skip_generic_params()?;
                }
                let body = self.parse_func_body(false)?;
                Ok(Expr {
                    span,
                    kind: ExprKind::Func(body),
                    paren: false,
                })
            }
            TokenKind::Kw(ref k) if k == "if" => self.parse_if_expr(),
            TokenKind::Op(ref o) if o == "..." => {
                self.advance();
                Ok(Expr {
                    span,
                    kind: ExprKind::Vararg,
                    paren: false,
                })
            }
            TokenKind::Op(ref o) if o == "{" => self.parse_table(),
            _ => self.parse_suffixed_expr(),
        }
    }

    fn parse_interp_str(&mut self) -> Result<Expr, LuauError> {
        let tok = self.advance();
        let span = Span {
            line: tok.line,
            col: tok.col,
        };
        let first = match tok.kind {
            TokenKind::InterpBegin(b) => b,
            _ => unreachable!(),
        };
        let mut parts = vec![InterpPart::Literal(first)];
        loop {
            let expr = self.parse_expr(1)?;
            parts.push(InterpPart::Expr(expr));
            let cur = self.cur().clone();
            match cur.kind {
                TokenKind::InterpMid(b) => {
                    self.advance();
                    parts.push(InterpPart::Literal(b));
                }
                TokenKind::InterpEnd(b) => {
                    self.advance();
                    parts.push(InterpPart::Literal(b));
                    break;
                }
                _ => {
                    return Err(LuauError::new(
                        format!("expected interpolated string continuation, got {:?}", cur.kind),
                        cur.line,
                        cur.col,
                    ));
                }
            }
        }
        Ok(Expr {
            span,
            kind: ExprKind::InterpStr(parts),
            paren: false,
        })
    }

    fn parse_if_expr(&mut self) -> Result<Expr, LuauError> {
        let tok = self.expect_kw("if")?;
        let c = self.parse_expr(1)?;
        self.expect_kw("then")?;
        let e = self.parse_expr(1)?;
        let mut branches = vec![(c, e)];
        while self.is_kw("elseif", 0) {
            self.advance();
            let c2 = self.parse_expr(1)?;
            self.expect_kw("then")?;
            let e2 = self.parse_expr(1)?;
            branches.push((c2, e2));
        }
        self.expect_kw("else")?;
        let else_e = self.parse_expr(1)?;
        Ok(Expr {
            span: Span {
                line: tok.line,
                col: tok.col,
            },
            kind: ExprKind::IfExpr {
                branches,
                else_expr: Box::new(else_e),
            },
            paren: false,
        })
    }

    fn parse_primary_expr(&mut self) -> Result<Expr, LuauError> {
        if self.is_op("(", 0) {
            self.advance();
            let mut expr = self.parse_expr(1)?;
            self.expect_op(")")?;
            expr.paren = true;
            return Ok(expr);
        }
        let t = self.cur().clone();
        if let TokenKind::Name(s) = t.kind {
            self.advance();
            return Ok(Expr {
                span: Span {
                    line: t.line,
                    col: t.col,
                },
                kind: ExprKind::Name {
                    name: s,
                    local_id: None,
                    alpha_name: None,
                    is_upval: false,
                },
                paren: false,
            });
        }
        Err(LuauError::new(
            format!("unexpected token in expression: {:?}", t.kind),
            t.line,
            t.col,
        ))
    }

    fn parse_suffixed_expr(&mut self) -> Result<Expr, LuauError> {
        let mut expr = self.parse_primary_expr()?;
        loop {
            if self.is_op(".", 0) {
                self.advance();
                let (fld, span) = self.expect_name()?;
                expr = Expr {
                    span,
                    kind: ExprKind::Field {
                        table: Box::new(expr),
                        field: fld,
                    },
                    paren: false,
                };
            } else if self.is_op("[", 0) {
                let tok = self.advance();
                let key = self.parse_expr(1)?;
                self.expect_op("]")?;
                expr = Expr {
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                    kind: ExprKind::Index {
                        table: Box::new(expr),
                        key: Box::new(key),
                    },
                    paren: false,
                };
            } else if self.is_op(":", 0) {
                self.advance();
                let (method, span) = self.expect_name()?;
                let args = self.parse_call_args()?;
                expr = Expr {
                    span,
                    kind: ExprKind::MethodCall {
                        obj: Box::new(expr),
                        method,
                        args,
                    },
                    paren: false,
                };
            } else if self.is_op("(", 0)
                || self.is_op("{", 0)
                || matches!(
                    self.cur().kind,
                    TokenKind::Str(_) | TokenKind::InterpSimple(_) | TokenKind::InterpBegin(_)
                )
            {
                let span = expr.span;
                let args = self.parse_call_args()?;
                expr = Expr {
                    span,
                    kind: ExprKind::Call {
                        func: Box::new(expr),
                        args,
                    },
                    paren: false,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_call_args(&mut self) -> Result<Vec<Expr>, LuauError> {
        if self.is_op("(", 0) {
            self.advance();
            let args = if self.is_op(")", 0) {
                Vec::new()
            } else {
                self.parse_expr_list()?
            };
            self.expect_op(")")?;
            return Ok(args);
        }
        if self.is_op("{", 0) {
            return Ok(vec![self.parse_table()?]);
        }
        let tok = self.cur().clone();
        match tok.kind {
            TokenKind::Str(b) | TokenKind::InterpSimple(b) => {
                self.advance();
                Ok(vec![Expr {
                    span: Span {
                        line: tok.line,
                        col: tok.col,
                    },
                    kind: ExprKind::Str(b),
                    paren: false,
                }])
            }
            TokenKind::InterpBegin(_) => Ok(vec![self.parse_interp_str()?]),
            _ => Err(LuauError::new(
                format!("expected function arguments, got {:?}", tok.kind),
                tok.line,
                tok.col,
            )),
        }
    }

    fn parse_table(&mut self) -> Result<Expr, LuauError> {
        let tok = self.expect_op("{")?;
        let mut fields = Vec::new();
        while !self.is_op("}", 0) {
            if self.is_op("[", 0) {
                self.advance();
                let key = self.parse_expr(1)?;
                self.expect_op("]")?;
                self.expect_op("=")?;
                let value = self.parse_expr(1)?;
                fields.push(TableField {
                    key: Some(key),
                    value,
                });
            } else if self.is_name(None, 0) && self.is_op("=", 1) {
                let (name, nspan) = self.expect_name()?;
                self.advance(); // '='
                let value = self.parse_expr(1)?;
                fields.push(TableField {
                    key: Some(Expr {
                        span: nspan,
                        kind: ExprKind::Str(name.into_bytes()),
                        paren: false,
                    }),
                    value,
                });
            } else {
                let value = self.parse_expr(1)?;
                fields.push(TableField { key: None, value });
            }
            if self.is_op(",", 0) || self.is_op(";", 0) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_op("}")?;
        Ok(Expr {
            span: Span {
                line: tok.line,
                col: tok.col,
            },
            kind: ExprKind::Table(fields),
            paren: false,
        })
    }
}

// ---- Alpha-renaming & Unique Local ID Resolution Pass ----

struct Scope {
    func_depth: usize,
    vars: HashMap<String, (usize, String)>,
}

struct LocalResolver {
    next_id: usize,
    scopes: Vec<Scope>,
}

impl LocalResolver {
    fn new() -> Self {
        Self {
            next_id: 0,
            scopes: vec![Scope {
                func_depth: 0,
                vars: HashMap::new(),
            }],
        }
    }

    fn push(&mut self, func_depth: usize) {
        self.scopes.push(Scope {
            func_depth,
            vars: HashMap::new(),
        });
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn cur_depth(&self) -> usize {
        self.scopes.last().map_or(0, |s| s.func_depth)
    }

    fn declare(&mut self, name: &str) -> (usize, String) {
        let id = self.next_id;
        self.next_id += 1;
        let alpha = format!("_v{id}");
        if let Some(sc) = self.scopes.last_mut() {
            sc.vars.insert(name.to_string(), (id, alpha.clone()));
        }
        (id, alpha)
    }

    fn lookup(&self, name: &str) -> Option<(usize, String, bool)> {
        let cd = self.cur_depth();
        for sc in self.scopes.iter().rev() {
            if let Some((id, alpha)) = sc.vars.get(name) {
                return Some((*id, alpha.clone(), sc.func_depth < cd));
            }
        }
        None
    }

    fn resolve_stmts(&mut self, stmts: &mut [Stmt]) {
        for s in stmts {
            self.resolve_stmt(s);
        }
    }

    fn resolve_stmt(&mut self, stmt: &mut Stmt) {
        match &mut stmt.kind {
            StmtKind::LocalDecl {
                names,
                values,
                local_ids,
                alpha_names,
            } => {
                for v in values.iter_mut() {
                    self.resolve_expr(v);
                }
                local_ids.clear();
                alpha_names.clear();
                for n in names.iter() {
                    let (id, alpha) = self.declare(n);
                    local_ids.push(id);
                    alpha_names.push(alpha);
                }
            }
            StmtKind::LocalFunc {
                name,
                func,
                local_id,
                alpha_name,
            } => {
                let (id, alpha) = self.declare(name);
                *local_id = Some(id);
                *alpha_name = Some(alpha);
                self.resolve_func(func);
            }
            StmtKind::Assign { targets, values } => {
                for t in targets.iter_mut() {
                    self.resolve_expr(t);
                }
                for v in values.iter_mut() {
                    self.resolve_expr(v);
                }
            }
            StmtKind::CompoundAssign { target, value, .. } => {
                self.resolve_expr(target);
                self.resolve_expr(value);
            }
            StmtKind::CallStmt(e) => self.resolve_expr(e),
            StmtKind::Do(body) => {
                self.push(self.cur_depth());
                self.resolve_stmts(body);
                self.pop();
            }
            StmtKind::While { cond, body } => {
                self.resolve_expr(cond);
                self.push(self.cur_depth());
                self.resolve_stmts(body);
                self.pop();
            }
            StmtKind::Repeat { body, cond } => {
                self.push(self.cur_depth());
                self.resolve_stmts(body);
                self.resolve_expr(cond);
                self.pop();
            }
            StmtKind::If {
                branches,
                else_body,
            } => {
                for (c, b) in branches.iter_mut() {
                    self.resolve_expr(c);
                    self.push(self.cur_depth());
                    self.resolve_stmts(b);
                    self.pop();
                }
                if let Some(eb) = else_body {
                    self.push(self.cur_depth());
                    self.resolve_stmts(eb);
                    self.pop();
                }
            }
            StmtKind::NumericFor {
                var,
                start,
                stop,
                step,
                body,
                var_id,
                var_alpha,
            } => {
                self.resolve_expr(start);
                self.resolve_expr(stop);
                if let Some(s) = step {
                    self.resolve_expr(s);
                }
                self.push(self.cur_depth());
                let (id, alpha) = self.declare(var);
                *var_id = Some(id);
                *var_alpha = Some(alpha);
                self.resolve_stmts(body);
                self.pop();
            }
            StmtKind::GenericFor {
                vars,
                iters,
                body,
                var_ids,
                var_alphas,
            } => {
                for it in iters.iter_mut() {
                    self.resolve_expr(it);
                }
                self.push(self.cur_depth());
                var_ids.clear();
                var_alphas.clear();
                for v in vars.iter() {
                    let (id, alpha) = self.declare(v);
                    var_ids.push(id);
                    var_alphas.push(alpha);
                }
                self.resolve_stmts(body);
                self.pop();
            }
            StmtKind::Return(vals) => {
                for v in vals.iter_mut() {
                    self.resolve_expr(v);
                }
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn resolve_func(&mut self, func: &mut FuncBody) {
        self.push(self.cur_depth() + 1);
        func.param_ids.clear();
        func.param_alphas.clear();
        for p in func.params.iter() {
            let (id, alpha) = self.declare(p);
            func.param_ids.push(id);
            func.param_alphas.push(alpha);
        }
        self.resolve_stmts(&mut func.body);
        self.pop();
    }

    fn resolve_expr(&mut self, expr: &mut Expr) {
        match &mut expr.kind {
            ExprKind::Name {
                name,
                local_id,
                alpha_name,
                is_upval,
            } => {
                if let Some((id, alpha, uv)) = self.lookup(name) {
                    *local_id = Some(id);
                    *alpha_name = Some(alpha);
                    *is_upval = uv;
                }
            }
            ExprKind::Unary { operand, .. } => self.resolve_expr(operand),
            ExprKind::Binary { left, right, .. } => {
                self.resolve_expr(left);
                self.resolve_expr(right);
            }
            ExprKind::Index { table, key } => {
                self.resolve_expr(table);
                self.resolve_expr(key);
            }
            ExprKind::Field { table, .. } => self.resolve_expr(table),
            ExprKind::Call { func, args } => {
                self.resolve_expr(func);
                for a in args.iter_mut() {
                    self.resolve_expr(a);
                }
            }
            ExprKind::MethodCall { obj, args, .. } => {
                self.resolve_expr(obj);
                for a in args.iter_mut() {
                    self.resolve_expr(a);
                }
            }
            ExprKind::Table(fields) => {
                for f in fields.iter_mut() {
                    if let Some(k) = &mut f.key {
                        self.resolve_expr(k);
                    }
                    self.resolve_expr(&mut f.value);
                }
            }
            ExprKind::Func(fb) => self.resolve_func(fb),
            ExprKind::IfExpr {
                branches,
                else_expr,
            } => {
                for (c, e) in branches.iter_mut() {
                    self.resolve_expr(c);
                    self.resolve_expr(e);
                }
                self.resolve_expr(else_expr);
            }
            ExprKind::InterpStr(parts) => {
                for p in parts.iter_mut() {
                    if let InterpPart::Expr(e) = p {
                        self.resolve_expr(e);
                    }
                }
            }
            ExprKind::Nil
            | ExprKind::Bool(_)
            | ExprKind::Num(_)
            | ExprKind::Str(_)
            | ExprKind::Vararg => {}
        }
    }
}

pub fn parse_luau(source: &str) -> Result<Chunk, LuauError> {
    let tokens = Lexer::new(source).tokenize()?;
    let mut chunk = Parser::new(tokens).parse_chunk()?;
    let mut resolver = LocalResolver::new();
    resolver.resolve_stmts(&mut chunk.body);
    Ok(chunk)
}
