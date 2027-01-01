//! Recursive-descent parser for the Alphex JavaScript subset.

use crate::ast::{
    ArrowBody, AssignOp, BinaryOp, Expr, FunctionDef, LogicalOp, Program, Stmt, UnaryOp, UpdateOp,
    VarKind,
};
use crate::lexer::{lex, Keyword, Punct, Token, TokenKind};
use crate::JsError;

/// Maximum parser nesting depth applied on top of the interpreter limit.
const MAX_PARSE_DEPTH: usize = 128;

/// Parses JavaScript `source` into a statement list.
pub(crate) fn parse(source: &str) -> Result<Program, JsError> {
    let tokens = lex(source)?;
    let mut parser = Parser {
        tokens,
        pos: 0,
        prev_line: 1,
        depth: 0,
        function_depth: 0,
        loop_depth: 0,
    };
    parser.parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    prev_line: usize,
    depth: usize,
    function_depth: usize,
    loop_depth: usize,
}

#[derive(Debug, Clone, Copy)]
enum BinaryToken {
    Bin(BinaryOp),
    Logic(LogicalOp),
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_at(&self, offset: usize) -> &TokenKind {
        let idx = (self.pos + offset).min(self.tokens.len() - 1);
        &self.tokens[idx].kind
    }

    fn line(&self) -> usize {
        self.peek().line
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        self.prev_line = token.line;
        token
    }

    fn error(&self, message: impl Into<String>) -> JsError {
        JsError::Syntax {
            line: self.line(),
            message: message.into(),
        }
    }

    fn enter(&mut self) -> Result<(), JsError> {
        self.depth += 1;
        if self.depth > MAX_PARSE_DEPTH {
            return Err(JsError::Syntax {
                line: self.line(),
                message: format!("nesting exceeds parser depth limit ({MAX_PARSE_DEPTH})"),
            });
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    fn is_punct(&self, punct: Punct) -> bool {
        matches!(self.peek_kind(), TokenKind::Punct(p) if *p == punct)
    }

    fn eat_punct(&mut self, punct: Punct) -> bool {
        if self.is_punct(punct) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, punct: Punct, what: &str) -> Result<(), JsError> {
        if self.eat_punct(punct) {
            Ok(())
        } else {
            Err(self.error(format!("expected {what}")))
        }
    }

    fn is_keyword(&self, keyword: Keyword) -> bool {
        matches!(self.peek_kind(), TokenKind::Keyword(k) if *k == keyword)
    }

    fn eat_keyword(&mut self, keyword: Keyword) -> bool {
        if self.is_keyword(keyword) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_keyword(&mut self, keyword: Keyword, what: &str) -> Result<(), JsError> {
        if self.eat_keyword(keyword) {
            Ok(())
        } else {
            Err(self.error(format!("expected {what}")))
        }
    }

    fn expect_ident(&mut self, what: &str) -> Result<String, JsError> {
        match self.peek_kind() {
            TokenKind::Ident(name) => {
                let name = name.clone();
                self.advance();
                Ok(name)
            }
            _ => Err(self.error(format!("expected {what}"))),
        }
    }

    fn consume_semicolon(&mut self) -> Result<(), JsError> {
        if self.eat_punct(Punct::Semicolon) {
            return Ok(());
        }
        if matches!(self.peek_kind(), TokenKind::Eof | TokenKind::Punct(Punct::RBrace)) {
            return Ok(());
        }
        if self.line() > self.prev_line {
            return Ok(());
        }
        Err(self.error("expected `;`"))
    }

    fn parse_program(&mut self) -> Result<Program, JsError> {
        let mut statements = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::Eof) {
            statements.push(self.parse_statement()?);
        }
        Ok(statements)
    }

    fn parse_block(&mut self) -> Result<Vec<Stmt>, JsError> {
        self.expect_punct(Punct::LBrace, "`{`")?;
        let mut statements = Vec::new();
        while !self.is_punct(Punct::RBrace) {
            if matches!(self.peek_kind(), TokenKind::Eof) {
                return Err(self.error("expected `}` to close block"));
            }
            statements.push(self.parse_statement()?);
        }
        self.expect_punct(Punct::RBrace, "`}`")?;
        Ok(statements)
    }

    fn parse_statement(&mut self) -> Result<Stmt, JsError> {
        self.enter()?;
        let result = self.parse_statement_inner();
        self.leave();
        result
    }

    fn parse_statement_inner(&mut self) -> Result<Stmt, JsError> {
        match self.peek_kind().clone() {
            TokenKind::Punct(Punct::Semicolon) => {
                self.advance();
                Ok(Stmt::Empty)
            }
            TokenKind::Punct(Punct::LBrace) => {
                let body = self.parse_block()?;
                Ok(Stmt::Block(body))
            }
            TokenKind::Keyword(Keyword::Var) => {
                let stmt = self.parse_var_decl()?;
                self.consume_semicolon()?;
                Ok(stmt)
            }
            TokenKind::Keyword(Keyword::Let) => {
                let stmt = self.parse_var_decl()?;
                self.consume_semicolon()?;
                Ok(stmt)
            }
            TokenKind::Keyword(Keyword::Const) => {
                let stmt = self.parse_var_decl()?;
                self.consume_semicolon()?;
                Ok(stmt)
            }
            TokenKind::Keyword(Keyword::Function) => {
                let def = self.parse_function_def(true)?;
                Ok(Stmt::FunctionDecl(def))
            }
            TokenKind::Keyword(Keyword::If) => self.parse_if(),
            TokenKind::Keyword(Keyword::While) => self.parse_while(),
            TokenKind::Keyword(Keyword::Do) => self.parse_do_while(),
            TokenKind::Keyword(Keyword::For) => self.parse_for(),
            TokenKind::Keyword(Keyword::Return) => self.parse_return(),
            TokenKind::Keyword(Keyword::Break) => {
                if self.loop_depth == 0 {
                    return Err(self.error("`break` outside of loop"));
                }
                self.advance();
                self.consume_semicolon()?;
                Ok(Stmt::Break)
            }
            TokenKind::Keyword(Keyword::Continue) => {
                if self.loop_depth == 0 {
                    return Err(self.error("`continue` outside of loop"));
                }
                self.advance();
                self.consume_semicolon()?;
                Ok(Stmt::Continue)
            }
            TokenKind::Keyword(Keyword::Throw) => self.parse_throw(),
            TokenKind::Keyword(Keyword::Try) => self.parse_try(),
            _ => {
                let expr = self.parse_expression()?;
                self.consume_semicolon()?;
                Ok(Stmt::Expr(expr))
            }
        }
    }

    fn parse_var_decl(&mut self) -> Result<Stmt, JsError> {
        let kind = match self.peek_kind() {
            TokenKind::Keyword(Keyword::Var) => VarKind::Var,
            TokenKind::Keyword(Keyword::Let) => VarKind::Let,
            TokenKind::Keyword(Keyword::Const) => VarKind::Const,
            _ => return Err(self.error("expected variable declaration")),
        };
        self.advance();
        let mut declarations = Vec::new();
        loop {
            let name = self.expect_ident("variable name")?;
            let init = if self.eat_punct(Punct::Eq) {
                Some(self.parse_assignment()?)
            } else {
                None
            };
            if kind == VarKind::Const && init.is_none() {
                return Err(self.error("const declaration requires an initializer"));
            }
            declarations.push((name, init));
            if !self.eat_punct(Punct::Comma) {
                break;
            }
        }
        Ok(Stmt::VarDecl { kind, declarations })
    }

    fn parse_params(&mut self) -> Result<Vec<String>, JsError> {
        self.expect_punct(Punct::LParen, "`(`")?;
        let mut params = Vec::new();
        if !self.is_punct(Punct::RParen) {
            loop {
                params.push(self.expect_ident("parameter name")?);
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.is_punct(Punct::RParen) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RParen, "`)`")?;
        Ok(params)
    }

    fn parse_function_def(&mut self, require_name: bool) -> Result<FunctionDef, JsError> {
        self.expect_keyword(Keyword::Function, "`function`")?;
        let name = if matches!(self.peek_kind(), TokenKind::Ident(_)) {
            Some(self.expect_ident("function name")?)
        } else if require_name {
            return Err(self.error("expected function name"));
        } else {
            None
        };
        let params = self.parse_params()?;
        self.function_depth += 1;
        let body_result = self.parse_block();
        self.function_depth -= 1;
        let body = body_result?;
        Ok(FunctionDef { name, params, body })
    }

    fn parse_if(&mut self) -> Result<Stmt, JsError> {
        self.expect_keyword(Keyword::If, "`if`")?;
        self.expect_punct(Punct::LParen, "`(` after `if`")?;
        let test = self.parse_expression()?;
        self.expect_punct(Punct::RParen, "`)` after condition")?;
        let consequent = Box::new(self.parse_statement()?);
        let alternate = if self.eat_keyword(Keyword::Else) {
            Some(Box::new(self.parse_statement()?))
        } else {
            None
        };
        Ok(Stmt::If {
            test,
            consequent,
            alternate,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, JsError> {
        self.expect_keyword(Keyword::While, "`while`")?;
        self.expect_punct(Punct::LParen, "`(` after `while`")?;
        let test = self.parse_expression()?;
        self.expect_punct(Punct::RParen, "`)` after condition")?;
        let body = self.parse_loop_body()?;
        Ok(Stmt::While { test, body })
    }

    fn parse_do_while(&mut self) -> Result<Stmt, JsError> {
        self.expect_keyword(Keyword::Do, "`do`")?;
        let body = self.parse_loop_body()?;
        self.expect_keyword(Keyword::While, "`while` after `do` body")?;
        self.expect_punct(Punct::LParen, "`(` after `while`")?;
        let test = self.parse_expression()?;
        self.expect_punct(Punct::RParen, "`)` after condition")?;
        let _ = self.eat_punct(Punct::Semicolon);
        Ok(Stmt::DoWhile { body, test })
    }

    fn parse_for(&mut self) -> Result<Stmt, JsError> {
        self.expect_keyword(Keyword::For, "`for`")?;
        self.expect_punct(Punct::LParen, "`(` after `for`")?;
        let init = if self.eat_punct(Punct::Semicolon) {
            None
        } else if matches!(
            self.peek_kind(),
            TokenKind::Keyword(Keyword::Var | Keyword::Let | Keyword::Const)
        ) {
            let decl = self.parse_var_decl()?;
            self.expect_punct(Punct::Semicolon, "`;` after for initializer")?;
            Some(Box::new(decl))
        } else {
            let expr = self.parse_expression()?;
            self.expect_punct(Punct::Semicolon, "`;` after for initializer")?;
            Some(Box::new(Stmt::Expr(expr)))
        };
        let test = if self.is_punct(Punct::Semicolon) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_punct(Punct::Semicolon, "`;` after for condition")?;
        let update = if self.is_punct(Punct::RParen) {
            None
        } else {
            Some(self.parse_expression()?)
        };
        self.expect_punct(Punct::RParen, "`)` after for clauses")?;
        let body = self.parse_loop_body()?;
        Ok(Stmt::For {
            init,
            test,
            update,
            body,
        })
    }

    fn parse_loop_body(&mut self) -> Result<Box<Stmt>, JsError> {
        self.loop_depth += 1;
        let body = self.parse_statement();
        self.loop_depth -= 1;
        Ok(Box::new(body?))
    }

    fn parse_return(&mut self) -> Result<Stmt, JsError> {
        if self.function_depth == 0 {
            return Err(self.error("`return` outside of function"));
        }
        let line = self.peek().line;
        self.advance();
        if matches!(
            self.peek_kind(),
            TokenKind::Punct(Punct::Semicolon | Punct::RBrace) | TokenKind::Eof
        ) || self.peek().line > line
        {
            let _ = self.eat_punct(Punct::Semicolon);
            return Ok(Stmt::Return(None));
        }
        let value = self.parse_expression()?;
        self.consume_semicolon()?;
        Ok(Stmt::Return(Some(value)))
    }

    fn parse_throw(&mut self) -> Result<Stmt, JsError> {
        let line = self.peek().line;
        self.advance();
        if self.peek().line > line {
            return Err(self.error("illegal newline after `throw`"));
        }
        let value = self.parse_expression()?;
        self.consume_semicolon()?;
        Ok(Stmt::Throw(value))
    }

    fn parse_try(&mut self) -> Result<Stmt, JsError> {
        self.expect_keyword(Keyword::Try, "`try`")?;
        let block = self.parse_block()?;
        let catch = if self.eat_keyword(Keyword::Catch) {
            let param = if self.eat_punct(Punct::LParen) {
                let name = self.expect_ident("catch parameter")?;
                self.expect_punct(Punct::RParen, "`)` after catch parameter")?;
                name
            } else {
                return Err(self.error("expected `(` after `catch`"));
            };
            let body = self.parse_block()?;
            Some((param, body))
        } else {
            None
        };
        let finally = if self.eat_keyword(Keyword::Finally) {
            Some(self.parse_block()?)
        } else {
            None
        };
        if catch.is_none() && finally.is_none() {
            return Err(self.error("`try` requires `catch` or `finally`"));
        }
        Ok(Stmt::Try {
            block,
            catch,
            finally,
        })
    }

    fn parse_expression(&mut self) -> Result<Expr, JsError> {
        let first = self.parse_assignment()?;
        if !self.is_punct(Punct::Comma) {
            return Ok(first);
        }
        let mut items = vec![first];
        while self.eat_punct(Punct::Comma) {
            items.push(self.parse_assignment()?);
        }
        Ok(Expr::Sequence(items))
    }

    fn parse_assignment(&mut self) -> Result<Expr, JsError> {
        self.enter()?;
        let result = self.parse_assignment_inner();
        self.leave();
        result
    }

    fn parse_assignment_inner(&mut self) -> Result<Expr, JsError> {
        if let Some(arrow) = self.try_parse_arrow()? {
            return Ok(arrow);
        }
        let left = self.parse_conditional()?;
        let op = match self.peek_kind() {
            TokenKind::Punct(Punct::Eq) => Some(AssignOp::Assign),
            TokenKind::Punct(Punct::PlusEq) => Some(AssignOp::Add),
            TokenKind::Punct(Punct::MinusEq) => Some(AssignOp::Sub),
            TokenKind::Punct(Punct::StarEq) => Some(AssignOp::Mul),
            TokenKind::Punct(Punct::SlashEq) => Some(AssignOp::Div),
            TokenKind::Punct(Punct::PercentEq) => Some(AssignOp::Rem),
            _ => None,
        };
        let Some(op) = op else {
            return Ok(left);
        };
        if !matches!(left, Expr::Ident(_) | Expr::Member { .. }) {
            return Err(self.error("invalid assignment target"));
        }
        self.advance();
        let value = self.parse_assignment()?;
        Ok(Expr::Assign {
            op,
            target: Box::new(left),
            value: Box::new(value),
        })
    }

    fn try_parse_arrow(&mut self) -> Result<Option<Expr>, JsError> {
        if let TokenKind::Ident(name) = self.peek_kind().clone() {
            if matches!(self.peek_at(1), TokenKind::Punct(Punct::Arrow)) {
                self.advance();
                self.advance();
                let body = self.parse_arrow_body()?;
                return Ok(Some(Expr::Arrow {
                    params: vec![name],
                    body,
                }));
            }
        }
        if !self.is_punct(Punct::LParen) {
            return Ok(None);
        }
        let save = self.pos;
        let mut idx = self.pos + 1;
        let mut params: Vec<String> = Vec::new();
        let mut valid = true;
        match self.tokens.get(idx).map(|t| &t.kind) {
            Some(TokenKind::Punct(Punct::RParen)) => idx += 1,
            _ => loop {
                match self.tokens.get(idx).map(|t| &t.kind) {
                    Some(TokenKind::Ident(name)) => {
                        params.push(name.clone());
                        idx += 1;
                    }
                    _ => {
                        valid = false;
                        break;
                    }
                }
                match self.tokens.get(idx).map(|t| &t.kind) {
                    Some(TokenKind::Punct(Punct::Comma)) => idx += 1,
                    Some(TokenKind::Punct(Punct::RParen)) => {
                        idx += 1;
                        break;
                    }
                    _ => {
                        valid = false;
                        break;
                    }
                }
            },
        }
        if valid
            && matches!(
                self.tokens.get(idx).map(|t| &t.kind),
                Some(TokenKind::Punct(Punct::Arrow))
            )
        {
            self.pos = idx + 1;
            self.prev_line = self.tokens[idx].line;
            let body = self.parse_arrow_body()?;
            return Ok(Some(Expr::Arrow { params, body }));
        }
        self.pos = save;
        Ok(None)
    }

    fn parse_arrow_body(&mut self) -> Result<ArrowBody, JsError> {
        if self.is_punct(Punct::LBrace) {
            self.function_depth += 1;
            let body = self.parse_block();
            self.function_depth -= 1;
            Ok(ArrowBody::Block(body?))
        } else {
            let expr = self.parse_assignment()?;
            Ok(ArrowBody::Expr(Box::new(expr)))
        }
    }

    fn parse_conditional(&mut self) -> Result<Expr, JsError> {
        let test = self.parse_binary_expr(1)?;
        if self.eat_punct(Punct::Question) {
            let consequent = self.parse_assignment()?;
            self.expect_punct(Punct::Colon, "`:` in conditional expression")?;
            let alternate = self.parse_assignment()?;
            return Ok(Expr::Conditional {
                test: Box::new(test),
                consequent: Box::new(consequent),
                alternate: Box::new(alternate),
            });
        }
        Ok(test)
    }

    fn peek_binary(&self) -> Option<(u8, bool, BinaryToken)> {
        let TokenKind::Punct(p) = self.peek_kind() else {
            return None;
        };
        Some(match p {
            Punct::QuestionQuestion => (1, false, BinaryToken::Logic(LogicalOp::Nullish)),
            Punct::OrOr => (2, false, BinaryToken::Logic(LogicalOp::Or)),
            Punct::AndAnd => (3, false, BinaryToken::Logic(LogicalOp::And)),
            Punct::Pipe => (4, false, BinaryToken::Bin(BinaryOp::BitOr)),
            Punct::Caret => (5, false, BinaryToken::Bin(BinaryOp::BitXor)),
            Punct::Amp => (6, false, BinaryToken::Bin(BinaryOp::BitAnd)),
            Punct::EqEq => (7, false, BinaryToken::Bin(BinaryOp::LooseEq)),
            Punct::BangEq => (7, false, BinaryToken::Bin(BinaryOp::LooseNe)),
            Punct::EqEqEq => (7, false, BinaryToken::Bin(BinaryOp::StrictEq)),
            Punct::BangEqEq => (7, false, BinaryToken::Bin(BinaryOp::StrictNe)),
            Punct::Lt => (8, false, BinaryToken::Bin(BinaryOp::Lt)),
            Punct::LtEq => (8, false, BinaryToken::Bin(BinaryOp::Le)),
            Punct::Gt => (8, false, BinaryToken::Bin(BinaryOp::Gt)),
            Punct::GtEq => (8, false, BinaryToken::Bin(BinaryOp::Ge)),
            Punct::Shl => (9, false, BinaryToken::Bin(BinaryOp::Shl)),
            Punct::Shr => (9, false, BinaryToken::Bin(BinaryOp::Shr)),
            Punct::UShr => (9, false, BinaryToken::Bin(BinaryOp::UShr)),
            Punct::Plus => (10, false, BinaryToken::Bin(BinaryOp::Add)),
            Punct::Minus => (10, false, BinaryToken::Bin(BinaryOp::Sub)),
            Punct::Star => (11, false, BinaryToken::Bin(BinaryOp::Mul)),
            Punct::Slash => (11, false, BinaryToken::Bin(BinaryOp::Div)),
            Punct::Percent => (11, false, BinaryToken::Bin(BinaryOp::Rem)),
            Punct::StarStar => (12, true, BinaryToken::Bin(BinaryOp::Pow)),
            _ => return None,
        })
    }

    fn parse_binary_expr(&mut self, min_prec: u8) -> Result<Expr, JsError> {
        self.enter()?;
        let result = self.parse_binary_inner(min_prec);
        self.leave();
        result
    }

    fn parse_binary_inner(&mut self, min_prec: u8) -> Result<Expr, JsError> {
        let mut left = self.parse_unary()?;
        while let Some((prec, right_assoc, op)) = self.peek_binary() {
            if prec < min_prec {
                break;
            }
            self.advance();
            let next_min = if right_assoc { prec } else { prec + 1 };
            let right = self.parse_binary_expr(next_min)?;
            left = match op {
                BinaryToken::Bin(op) => Expr::Binary {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
                BinaryToken::Logic(op) => Expr::Logical {
                    op,
                    left: Box::new(left),
                    right: Box::new(right),
                },
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, JsError> {
        self.enter()?;
        let result = self.parse_unary_inner();
        self.leave();
        result
    }

    fn parse_unary_inner(&mut self) -> Result<Expr, JsError> {
        if self.is_keyword(Keyword::New) {
            let constructed = self.parse_new()?;
            return self.parse_postfix_tail(constructed);
        }
        let unary = match self.peek_kind() {
            TokenKind::Punct(Punct::Bang) => Some(UnaryOp::Not),
            TokenKind::Punct(Punct::Minus) => Some(UnaryOp::Neg),
            TokenKind::Punct(Punct::Plus) => Some(UnaryOp::Plus),
            TokenKind::Punct(Punct::Tilde) => Some(UnaryOp::BitNot),
            TokenKind::Keyword(Keyword::Typeof) => Some(UnaryOp::Typeof),
            TokenKind::Keyword(Keyword::Void) => Some(UnaryOp::Void),
            _ => None,
        };
        if let Some(op) = unary {
            self.advance();
            let arg = self.parse_unary()?;
            return Ok(Expr::Unary {
                op,
                arg: Box::new(arg),
            });
        }
        if self.is_punct(Punct::PlusPlus) || self.is_punct(Punct::MinusMinus) {
            let op = if self.is_punct(Punct::PlusPlus) {
                UpdateOp::Inc
            } else {
                UpdateOp::Dec
            };
            self.advance();
            let target = self.parse_unary()?;
            if !matches!(target, Expr::Ident(_) | Expr::Member { .. }) {
                return Err(self.error("invalid update target"));
            }
            return Ok(Expr::Update {
                op,
                prefix: true,
                target: Box::new(target),
            });
        }
        let expr = self.parse_call_member()?;
        if self.peek().line == self.prev_line
            && (self.is_punct(Punct::PlusPlus) || self.is_punct(Punct::MinusMinus))
            && matches!(expr, Expr::Ident(_) | Expr::Member { .. })
        {
            let op = if self.is_punct(Punct::PlusPlus) {
                UpdateOp::Inc
            } else {
                UpdateOp::Dec
            };
            self.advance();
            return Ok(Expr::Update {
                op,
                prefix: false,
                target: Box::new(expr),
            });
        }
        Ok(expr)
    }

    fn parse_new(&mut self) -> Result<Expr, JsError> {
        self.expect_keyword(Keyword::New, "`new`")?;
        let mut callee = self.parse_primary()?;
        loop {
            if self.eat_punct(Punct::Dot) {
                let name = self.parse_property_name()?;
                callee = Expr::Member {
                    object: Box::new(callee),
                    property: Box::new(Expr::String(name)),
                    computed: false,
                };
            } else if self.eat_punct(Punct::LBracket) {
                let property = self.parse_expression()?;
                self.expect_punct(Punct::RBracket, "`]`")?;
                callee = Expr::Member {
                    object: Box::new(callee),
                    property: Box::new(property),
                    computed: true,
                };
            } else {
                break;
            }
        }
        let mut args = Vec::new();
        if self.eat_punct(Punct::LParen) {
            if !self.is_punct(Punct::RParen) {
                loop {
                    args.push(self.parse_assignment()?);
                    if !self.eat_punct(Punct::Comma) {
                        break;
                    }
                    if self.is_punct(Punct::RParen) {
                        break;
                    }
                }
            }
            self.expect_punct(Punct::RParen, "`)` after constructor arguments")?;
        }
        Ok(Expr::New {
            callee: Box::new(callee),
            args,
        })
    }

    fn parse_property_name(&mut self) -> Result<String, JsError> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(name)
            }
            TokenKind::Keyword(keyword) => {
                self.advance();
                Ok(keyword.as_str().to_string())
            }
            _ => Err(self.error("expected property name after `.`")),
        }
    }

    fn parse_call_member(&mut self) -> Result<Expr, JsError> {
        let expr = self.parse_primary()?;
        self.parse_postfix_tail(expr)
    }

    fn parse_postfix_tail(&mut self, mut expr: Expr) -> Result<Expr, JsError> {
        loop {
            if self.eat_punct(Punct::Dot) {
                let name = self.parse_property_name()?;
                expr = Expr::Member {
                    object: Box::new(expr),
                    property: Box::new(Expr::String(name)),
                    computed: false,
                };
            } else if self.eat_punct(Punct::LBracket) {
                let property = self.parse_expression()?;
                self.expect_punct(Punct::RBracket, "`]`")?;
                expr = Expr::Member {
                    object: Box::new(expr),
                    property: Box::new(property),
                    computed: true,
                };
            } else if self.eat_punct(Punct::LParen) {
                let mut args = Vec::new();
                if !self.is_punct(Punct::RParen) {
                    loop {
                        args.push(self.parse_assignment()?);
                        if !self.eat_punct(Punct::Comma) {
                            break;
                        }
                        if self.is_punct(Punct::RParen) {
                            break;
                        }
                    }
                }
                self.expect_punct(Punct::RParen, "`)` after arguments")?;
                expr = Expr::Call {
                    callee: Box::new(expr),
                    args,
                };
            } else {
                break;
            }
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, JsError> {
        self.enter()?;
        let result = self.parse_primary_inner();
        self.leave();
        result
    }

    fn parse_primary_inner(&mut self) -> Result<Expr, JsError> {
        match self.peek_kind().clone() {
            TokenKind::Number(n) => {
                self.advance();
                Ok(Expr::Number(n))
            }
            TokenKind::String(s) => {
                self.advance();
                Ok(Expr::String(s))
            }
            TokenKind::Ident(name) => {
                self.advance();
                Ok(Expr::Ident(name))
            }
            TokenKind::Keyword(Keyword::True) => {
                self.advance();
                Ok(Expr::Bool(true))
            }
            TokenKind::Keyword(Keyword::False) => {
                self.advance();
                Ok(Expr::Bool(false))
            }
            TokenKind::Keyword(Keyword::Null) => {
                self.advance();
                Ok(Expr::Null)
            }
            TokenKind::Keyword(Keyword::Undefined) => {
                self.advance();
                Ok(Expr::Undefined)
            }
            TokenKind::Keyword(Keyword::This) => {
                self.advance();
                Ok(Expr::This)
            }
            TokenKind::Keyword(Keyword::Function) => {
                let def = self.parse_function_def(false)?;
                Ok(Expr::Function(def))
            }
            TokenKind::Punct(Punct::LParen) => {
                self.advance();
                let expr = self.parse_expression()?;
                self.expect_punct(Punct::RParen, "`)`")?;
                Ok(expr)
            }
            TokenKind::Punct(Punct::LBracket) => self.parse_array_literal(),
            TokenKind::Punct(Punct::LBrace) => self.parse_object_literal(),
            TokenKind::Keyword(k) => Err(self.error(format!(
                "unexpected keyword `{}` in expression",
                k.as_str()
            ))),
            _ => Err(self.error("unexpected token in expression")),
        }
    }

    fn parse_array_literal(&mut self) -> Result<Expr, JsError> {
        self.expect_punct(Punct::LBracket, "`[`")?;
        let mut items = Vec::new();
        if !self.is_punct(Punct::RBracket) {
            loop {
                if self.is_punct(Punct::Comma) {
                    return Err(self.error("array elisions are not supported"));
                }
                items.push(self.parse_assignment()?);
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.is_punct(Punct::RBracket) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RBracket, "`]`")?;
        Ok(Expr::Array(items))
    }

    fn parse_object_literal(&mut self) -> Result<Expr, JsError> {
        self.expect_punct(Punct::LBrace, "`{`")?;
        let mut props = Vec::new();
        if !self.is_punct(Punct::RBrace) {
            loop {
                let key = match self.peek_kind().clone() {
                    TokenKind::Ident(name) => {
                        self.advance();
                        name
                    }
                    TokenKind::String(text) => {
                        self.advance();
                        text
                    }
                    TokenKind::Keyword(k) => {
                        self.advance();
                        k.as_str().to_string()
                    }
                    TokenKind::Number(n) => {
                        self.advance();
                        crate::value::number_to_string(n)
                    }
                    _ => return Err(self.error("expected object property name")),
                };
                let value = if self.eat_punct(Punct::Colon) {
                    self.parse_assignment()?
                } else if matches!(self.peek_kind(), TokenKind::Punct(Punct::Comma | Punct::RBrace))
                {
                    Expr::Ident(key.clone())
                } else {
                    return Err(self.error("expected `:` after object property name"));
                };
                props.push((key, value));
                if !self.eat_punct(Punct::Comma) {
                    break;
                }
                if self.is_punct(Punct::RBrace) {
                    break;
                }
            }
        }
        self.expect_punct(Punct::RBrace, "`}`")?;
        Ok(Expr::Object(props))
    }
}
