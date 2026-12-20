//! Luau AST -> custom fixed-width 4-integer VM bytecode compiler.

use std::collections::HashMap;

use crate::ast::{BinOp, Chunk, Expr, ExprKind, FuncBody, InterpPart, Stmt, StmtKind, UnaryOp};
use crate::lexer::LuauError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum OpCode {
    LoadK = 0,
    LoadBool,
    LoadNil,
    Move,
    GetLocal,
    SetLocal,
    GetUpval,
    SetUpval,
    NewTable,
    GetTable,
    SetTable,
    Add,
    Sub,
    Mul,
    Div,
    IDiv,
    Mod,
    Pow,
    Unm,
    Not,
    Len,
    Concat,
    Eq,
    Lt,
    Le,
    Jmp,
    JmpIf,
    JmpIfNot,
    Call,
    TailCall,
    Return,
    ForLoop,
    ForInit,
    TForCall,
    TForLoop,
    Closure,
    Vararg,
    GetGlobal,
    SetGlobal,
    SetList,
    Close,
}

pub const ALL_OPCODES: &[OpCode] = &[
    OpCode::LoadK,
    OpCode::LoadBool,
    OpCode::LoadNil,
    OpCode::Move,
    OpCode::GetLocal,
    OpCode::SetLocal,
    OpCode::GetUpval,
    OpCode::SetUpval,
    OpCode::NewTable,
    OpCode::GetTable,
    OpCode::SetTable,
    OpCode::Add,
    OpCode::Sub,
    OpCode::Mul,
    OpCode::Div,
    OpCode::IDiv,
    OpCode::Mod,
    OpCode::Pow,
    OpCode::Unm,
    OpCode::Not,
    OpCode::Len,
    OpCode::Concat,
    OpCode::Eq,
    OpCode::Lt,
    OpCode::Le,
    OpCode::Jmp,
    OpCode::JmpIf,
    OpCode::JmpIfNot,
    OpCode::Call,
    OpCode::TailCall,
    OpCode::Return,
    OpCode::ForLoop,
    OpCode::ForInit,
    OpCode::TForCall,
    OpCode::TForLoop,
    OpCode::Closure,
    OpCode::Vararg,
    OpCode::GetGlobal,
    OpCode::SetGlobal,
    OpCode::SetList,
    OpCode::Close,
];

#[derive(Debug, Clone)]
pub enum Constant {
    Num(f64),
    Str(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct Proto {
    pub num_params: u32,
    pub is_vararg: bool,
    pub max_reg: u32,
    pub instructions: Vec<(OpCode, u32, u32, u32)>,
    pub constants: Vec<Constant>,
    pub protos: Vec<Proto>,
    pub upvals: Vec<(u32, u32)>, // (is_local: 1|0, 1-based slot or parent upval idx)
}

#[derive(Clone)]
struct LocalVar {
    reg: u32,
    captured: bool,
}

#[derive(Clone)]
struct ScopeFrame {
    saved_reg: u32,
    locals: HashMap<usize, LocalVar>,
}

struct LoopCtx {
    scope_depth: usize,
    base_reg: u32,
    break_jmps: Vec<usize>,
    continue_jmps: Vec<usize>,
}

#[derive(Hash, PartialEq, Eq)]
enum ConstKey {
    Num(u64),
    Str(Vec<u8>),
}

struct FuncState {
    proto: Proto,
    free_reg: u32,
    scopes: Vec<ScopeFrame>,
    loops: Vec<LoopCtx>,
    const_map: HashMap<ConstKey, u32>,
    upval_map: HashMap<usize, u32>,
}

impl FuncState {
    fn new(num_params: u32, is_vararg: bool) -> Self {
        Self {
            proto: Proto {
                num_params,
                is_vararg,
                max_reg: num_params.max(1),
                instructions: Vec::new(),
                constants: Vec::new(),
                protos: Vec::new(),
                upvals: Vec::new(),
            },
            free_reg: 1,
            scopes: vec![ScopeFrame {
                saved_reg: 1,
                locals: HashMap::new(),
            }],
            loops: Vec::new(),
            const_map: HashMap::new(),
            upval_map: HashMap::new(),
        }
    }

    fn alloc_reg(&mut self, count: u32) -> u32 {
        let r = self.free_reg;
        self.free_reg += count;
        if self.free_reg - 1 > self.proto.max_reg {
            self.proto.max_reg = self.free_reg - 1;
        }
        r
    }

    fn push_scope(&mut self) {
        self.scopes.push(ScopeFrame {
            saved_reg: self.free_reg,
            locals: HashMap::new(),
        });
    }

    fn pop_scope(&mut self) {
        if let Some(sc) = self.scopes.pop() {
            if sc.locals.values().any(|v| v.captured) {
                self.emit(OpCode::Close, sc.saved_reg, 0, 0);
            }
            self.free_reg = sc.saved_reg;
        }
    }

    fn declare_local(&mut self, local_id: usize, reg: Option<u32>) -> u32 {
        let r = reg.unwrap_or_else(|| self.alloc_reg(1));
        if let Some(sc) = self.scopes.last_mut() {
            sc.locals.insert(
                local_id,
                LocalVar {
                    reg: r,
                    captured: false,
                },
            );
        }
        r
    }

    fn find_local(&self, local_id: usize) -> Option<u32> {
        for sc in self.scopes.iter().rev() {
            if let Some(lv) = sc.locals.get(&local_id) {
                return Some(lv.reg);
            }
        }
        None
    }

    fn mark_local_captured(&mut self, local_id: usize) -> Option<u32> {
        for sc in self.scopes.iter_mut().rev() {
            if let Some(lv) = sc.locals.get_mut(&local_id) {
                lv.captured = true;
                return Some(lv.reg);
            }
        }
        None
    }

    fn const_num(&mut self, val: f64) -> u32 {
        let key = ConstKey::Num(val.to_bits());
        if let Some(&idx) = self.const_map.get(&key) {
            return idx;
        }
        self.proto.constants.push(Constant::Num(val));
        let idx = self.proto.constants.len() as u32;
        self.const_map.insert(key, idx);
        idx
    }

    fn const_str(&mut self, val: &[u8]) -> u32 {
        let key = ConstKey::Str(val.to_vec());
        if let Some(&idx) = self.const_map.get(&key) {
            return idx;
        }
        self.proto.constants.push(Constant::Str(val.to_vec()));
        let idx = self.proto.constants.len() as u32;
        self.const_map.insert(key, idx);
        idx
    }

    fn emit(&mut self, op: OpCode, a: u32, b: u32, c: u32) -> usize {
        self.proto.instructions.push((op, a, b, c));
        self.proto.instructions.len() // 1-based pc
    }

    fn next_pc(&self) -> u32 {
        (self.proto.instructions.len() + 1) as u32
    }

    fn patch_jmp(&mut self, instr_pc: usize, target_pc: u32) {
        let (op, a, _, c) = self.proto.instructions[instr_pc - 1];
        self.proto.instructions[instr_pc - 1] = (op, a, target_pc, c);
    }

    fn emit_close_to_depth(&mut self, scope_depth: usize, base_reg: u32) {
        let needs_close = self.scopes[scope_depth..]
            .iter()
            .any(|sc| sc.locals.values().any(|v| v.captured));
        if needs_close {
            self.emit(OpCode::Close, base_reg, 0, 0);
        }
    }
}

fn is_multiret(expr: &Expr) -> bool {
    !expr.paren
        && matches!(
            expr.kind,
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } | ExprKind::Vararg
        )
}

fn arith_op(op: BinOp) -> OpCode {
    match op {
        BinOp::Add => OpCode::Add,
        BinOp::Sub => OpCode::Sub,
        BinOp::Mul => OpCode::Mul,
        BinOp::Div => OpCode::Div,
        BinOp::IDiv => OpCode::IDiv,
        BinOp::Mod => OpCode::Mod,
        BinOp::Pow => OpCode::Pow,
        _ => unreachable!(),
    }
}

struct Compiler {
    stack: Vec<FuncState>,
}

impl Compiler {
    fn new() -> Self {
        Self { stack: Vec::new() }
    }

    fn cur(&self) -> &FuncState {
        self.stack.last().unwrap()
    }

    fn cur_mut(&mut self) -> &mut FuncState {
        self.stack.last_mut().unwrap()
    }

    fn resolve_upval_at(&mut self, depth: usize, local_id: usize) -> Option<u32> {
        if let Some(&idx) = self.stack[depth].upval_map.get(&local_id) {
            return Some(idx);
        }
        if depth == 0 {
            return None;
        }
        if let Some(reg) = self.stack[depth - 1].mark_local_captured(local_id) {
            let idx = (self.stack[depth].proto.upvals.len() + 1) as u32;
            self.stack[depth].proto.upvals.push((1, reg));
            self.stack[depth].upval_map.insert(local_id, idx);
            return Some(idx);
        }
        if let Some(puv) = self.resolve_upval_at(depth - 1, local_id) {
            let idx = (self.stack[depth].proto.upvals.len() + 1) as u32;
            self.stack[depth].proto.upvals.push((0, puv));
            self.stack[depth].upval_map.insert(local_id, idx);
            return Some(idx);
        }
        None
    }

    fn resolve_upval(&mut self, local_id: usize) -> Option<u32> {
        let depth = self.stack.len() - 1;
        self.resolve_upval_at(depth, local_id)
    }

    fn compile_stmts(&mut self, stmts: &[Stmt]) -> Result<(), LuauError> {
        for stmt in stmts {
            let saved = self.cur().free_reg;
            self.compile_stmt(stmt)?;
            if !matches!(
                stmt.kind,
                StmtKind::LocalDecl { .. } | StmtKind::LocalFunc { .. }
            ) {
                self.cur_mut().free_reg = saved;
            }
        }
        Ok(())
    }

    fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), LuauError> {
        match &stmt.kind {
            StmtKind::LocalDecl {
                values, local_ids, ..
            } => {
                let n = local_ids.len() as u32;
                let base = self.cur_mut().alloc_reg(n);
                if !values.is_empty() {
                    self.compile_expr_list_fixed(values, base, n)?;
                } else if n > 0 {
                    self.cur_mut().emit(OpCode::LoadNil, base, n - 1, 0);
                }
                for (i, &lid) in local_ids.iter().enumerate() {
                    self.cur_mut().declare_local(lid, Some(base + i as u32));
                }
                Ok(())
            }
            StmtKind::LocalFunc { func, local_id, .. } => {
                let reg = self.cur_mut().alloc_reg(1);
                let lid = local_id.unwrap();
                self.cur_mut().declare_local(lid, Some(reg));
                self.compile_closure(func, reg)
            }
            StmtKind::Assign { targets, values } => self.compile_assign(targets, values),
            StmtKind::CompoundAssign { op, target, value } => {
                self.compile_compound_assign(*op, target, value)
            }
            StmtKind::CallStmt(call) => {
                let base = self.cur().free_reg;
                self.compile_call(call, base, 0, false)
            }
            StmtKind::Do(body) => {
                self.cur_mut().push_scope();
                self.compile_stmts(body)?;
                self.cur_mut().pop_scope();
                Ok(())
            }
            StmtKind::If {
                branches,
                else_body,
            } => {
                let mut end_jmps = Vec::new();
                for (cond, body) in branches {
                    let creg = self.cur_mut().alloc_reg(1);
                    self.compile_expr(cond, creg)?;
                    let skip = self.cur_mut().emit(OpCode::JmpIfNot, creg, 0, 0);
                    self.cur_mut().free_reg = creg;
                    self.cur_mut().push_scope();
                    self.compile_stmts(body)?;
                    self.cur_mut().pop_scope();
                    end_jmps.push(self.cur_mut().emit(OpCode::Jmp, 0, 0, 0));
                    let pc = self.cur().next_pc();
                    self.cur_mut().patch_jmp(skip, pc);
                }
                if let Some(eb) = else_body {
                    self.cur_mut().push_scope();
                    self.compile_stmts(eb)?;
                    self.cur_mut().pop_scope();
                }
                let end_pc = self.cur().next_pc();
                for j in end_jmps {
                    self.cur_mut().patch_jmp(j, end_pc);
                }
                Ok(())
            }
            StmtKind::While { cond, body } => {
                let loop_start = self.cur().next_pc();
                let creg = self.cur_mut().alloc_reg(1);
                self.compile_expr(cond, creg)?;
                let exit_jmp = self.cur_mut().emit(OpCode::JmpIfNot, creg, 0, 0);
                self.cur_mut().free_reg = creg;

                let scope_depth = self.cur().scopes.len();
                let base_reg = self.cur().free_reg;
                self.cur_mut().loops.push(LoopCtx {
                    scope_depth,
                    base_reg,
                    break_jmps: Vec::new(),
                    continue_jmps: Vec::new(),
                });
                self.cur_mut().push_scope();
                self.compile_stmts(body)?;
                self.cur_mut().pop_scope();
                let ctx = self.cur_mut().loops.pop().unwrap();

                self.cur_mut().emit(OpCode::Jmp, 0, loop_start, 0);
                let end_pc = self.cur().next_pc();
                self.cur_mut().patch_jmp(exit_jmp, end_pc);
                for j in ctx.break_jmps {
                    self.cur_mut().patch_jmp(j, end_pc);
                }
                for j in ctx.continue_jmps {
                    self.cur_mut().patch_jmp(j, loop_start);
                }
                Ok(())
            }
            StmtKind::Repeat { body, cond } => {
                let loop_start = self.cur().next_pc();
                let scope_depth = self.cur().scopes.len();
                let base_reg = self.cur().free_reg;
                self.cur_mut().loops.push(LoopCtx {
                    scope_depth,
                    base_reg,
                    break_jmps: Vec::new(),
                    continue_jmps: Vec::new(),
                });
                self.cur_mut().push_scope();
                self.compile_stmts(body)?;
                let cond_pc = self.cur().next_pc();
                let creg = self.cur_mut().alloc_reg(1);
                self.compile_expr(cond, creg)?;
                let has_cap = self
                    .cur()
                    .scopes
                    .last()
                    .unwrap()
                    .locals
                    .values()
                    .any(|v| v.captured);
                let saved_sc_reg = self.cur().scopes.last().unwrap().saved_reg;
                if has_cap {
                    self.cur_mut().emit(OpCode::Close, saved_sc_reg, 0, 0);
                }
                self.cur_mut().emit(OpCode::JmpIfNot, creg, loop_start, 0);
                self.cur_mut().scopes.pop();
                self.cur_mut().free_reg = saved_sc_reg;
                let ctx = self.cur_mut().loops.pop().unwrap();

                let end_pc = self.cur().next_pc();
                for j in ctx.break_jmps {
                    self.cur_mut().patch_jmp(j, end_pc);
                }
                for j in ctx.continue_jmps {
                    self.cur_mut().patch_jmp(j, cond_pc);
                }
                Ok(())
            }
            StmtKind::NumericFor {
                start,
                stop,
                step,
                body,
                var_id,
                ..
            } => {
                self.cur_mut().push_scope();
                let base = self.cur_mut().alloc_reg(4);
                self.compile_expr(start, base)?;
                self.compile_expr(stop, base + 1)?;
                if let Some(st) = step {
                    self.compile_expr(st, base + 2)?;
                } else {
                    let k1 = self.cur_mut().const_num(1.0);
                    self.cur_mut().emit(OpCode::LoadK, base + 2, k1, 0);
                }
                let init_jmp = self.cur_mut().emit(OpCode::ForInit, base, 0, 0);
                let body_start = self.cur().next_pc();

                let scope_depth = self.cur().scopes.len();
                self.cur_mut().loops.push(LoopCtx {
                    scope_depth,
                    base_reg: base + 3,
                    break_jmps: Vec::new(),
                    continue_jmps: Vec::new(),
                });
                self.cur_mut().push_scope();
                self.cur_mut()
                    .declare_local(var_id.unwrap(), Some(base + 3));
                self.compile_stmts(body)?;
                self.cur_mut().pop_scope();
                let ctx = self.cur_mut().loops.pop().unwrap();

                let step_pc = self.cur().next_pc();
                self.cur_mut().emit(OpCode::ForLoop, base, body_start, 0);
                let end_pc = self.cur().next_pc();
                self.cur_mut().patch_jmp(init_jmp, end_pc);
                for j in ctx.break_jmps {
                    self.cur_mut().patch_jmp(j, end_pc);
                }
                for j in ctx.continue_jmps {
                    self.cur_mut().patch_jmp(j, step_pc);
                }
                self.cur_mut().pop_scope();
                Ok(())
            }
            StmtKind::GenericFor {
                iters,
                body,
                var_ids,
                ..
            } => {
                self.cur_mut().push_scope();
                let nvars = var_ids.len() as u32;
                let base = self.cur_mut().alloc_reg(3 + nvars);
                self.compile_expr_list_fixed(iters, base, 3)?;
                let jmp_call = self.cur_mut().emit(OpCode::Jmp, 0, 0, 0);
                let body_start = self.cur().next_pc();

                let scope_depth = self.cur().scopes.len();
                self.cur_mut().loops.push(LoopCtx {
                    scope_depth,
                    base_reg: base + 3,
                    break_jmps: Vec::new(),
                    continue_jmps: Vec::new(),
                });
                self.cur_mut().push_scope();
                for (i, &vid) in var_ids.iter().enumerate() {
                    self.cur_mut()
                        .declare_local(vid, Some(base + 3 + i as u32));
                }
                self.compile_stmts(body)?;
                self.cur_mut().pop_scope();
                let ctx = self.cur_mut().loops.pop().unwrap();

                let call_pc = self.cur().next_pc();
                self.cur_mut().patch_jmp(jmp_call, call_pc);
                self.cur_mut().emit(OpCode::TForCall, base, 0, nvars);
                self.cur_mut().emit(OpCode::TForLoop, base, body_start, 0);
                let end_pc = self.cur().next_pc();
                for j in ctx.break_jmps {
                    self.cur_mut().patch_jmp(j, end_pc);
                }
                for j in ctx.continue_jmps {
                    self.cur_mut().patch_jmp(j, call_pc);
                }
                self.cur_mut().pop_scope();
                Ok(())
            }
            StmtKind::Break => {
                let Some(ctx) = self.cur().loops.last() else {
                    return Err(LuauError::new(
                        "'break' outside of loop",
                        stmt.span.line,
                        stmt.span.col,
                    ));
                };
                let (sd, br) = (ctx.scope_depth, ctx.base_reg);
                self.cur_mut().emit_close_to_depth(sd, br);
                let j = self.cur_mut().emit(OpCode::Jmp, 0, 0, 0);
                self.cur_mut().loops.last_mut().unwrap().break_jmps.push(j);
                Ok(())
            }
            StmtKind::Continue => {
                let Some(ctx) = self.cur().loops.last() else {
                    return Err(LuauError::new(
                        "'continue' outside of loop",
                        stmt.span.line,
                        stmt.span.col,
                    ));
                };
                let (sd, br) = (ctx.scope_depth, ctx.base_reg);
                self.cur_mut().emit_close_to_depth(sd, br);
                let j = self.cur_mut().emit(OpCode::Jmp, 0, 0, 0);
                self.cur_mut()
                    .loops
                    .last_mut()
                    .unwrap()
                    .continue_jmps
                    .push(j);
                Ok(())
            }
            StmtKind::Return(values) => {
                if values.is_empty() {
                    self.cur_mut().emit_close_to_depth(0, 1);
                    self.cur_mut().emit(OpCode::Return, 1, 1, 0);
                    return Ok(());
                }
                if values.len() == 1
                    && !values[0].paren
                    && matches!(
                        values[0].kind,
                        ExprKind::Call { .. } | ExprKind::MethodCall { .. }
                    )
                {
                    let base = self.cur().free_reg;
                    self.cur_mut().emit_close_to_depth(0, 1);
                    return self.compile_call(&values[0], base, 0, true);
                }
                let base = self.cur().free_reg;
                let n = values.len() as u32;
                let is_open = self.compile_expr_list_open(values, base)?;
                self.cur_mut().emit_close_to_depth(0, 1);
                if is_open {
                    self.cur_mut().emit(OpCode::Return, base, 0, 0);
                } else {
                    self.cur_mut().emit(OpCode::Return, base, n + 1, 0);
                }
                Ok(())
            }
        }
    }

    fn compile_assign(&mut self, targets: &[Expr], values: &[Expr]) -> Result<(), LuauError> {
        enum Prep {
            Local(u32),
            Upval(u32),
            Global(u32),
            Table(u32, u32),
        }
        let saved = self.cur().free_reg;
        let mut prepared = Vec::with_capacity(targets.len());
        for tgt in targets {
            match &tgt.kind {
                ExprKind::Name { name, local_id, .. } => {
                    if let Some(lid) = local_id {
                        if let Some(reg) = self.cur().find_local(*lid) {
                            prepared.push(Prep::Local(reg));
                        } else {
                            let uv = self.resolve_upval(*lid).unwrap();
                            prepared.push(Prep::Upval(uv));
                        }
                    } else {
                        let k = self.cur_mut().const_str(name.as_bytes());
                        prepared.push(Prep::Global(k));
                    }
                }
                ExprKind::Field { table, field } => {
                    let treg = self.cur_mut().alloc_reg(1);
                    self.compile_expr(table, treg)?;
                    let kreg = self.cur_mut().alloc_reg(1);
                    let k = self.cur_mut().const_str(field.as_bytes());
                    self.cur_mut().emit(OpCode::LoadK, kreg, k, 0);
                    prepared.push(Prep::Table(treg, kreg));
                }
                ExprKind::Index { table, key } => {
                    let treg = self.cur_mut().alloc_reg(1);
                    self.compile_expr(table, treg)?;
                    let kreg = self.cur_mut().alloc_reg(1);
                    self.compile_expr(key, kreg)?;
                    prepared.push(Prep::Table(treg, kreg));
                }
                _ => {
                    return Err(LuauError::new(
                        "invalid assignment target",
                        tgt.span.line,
                        tgt.span.col,
                    ));
                }
            }
        }

        let n_tgt = prepared.len() as u32;
        let val_base = self.cur_mut().alloc_reg(n_tgt);
        self.compile_expr_list_fixed(values, val_base, n_tgt)?;

        for (i, p) in prepared.into_iter().enumerate().rev() {
            let vreg = val_base + i as u32;
            match p {
                Prep::Local(r) => {
                    self.cur_mut().emit(OpCode::SetLocal, r, vreg, 0);
                }
                Prep::Upval(u) => {
                    self.cur_mut().emit(OpCode::SetUpval, vreg, u, 0);
                }
                Prep::Global(k) => {
                    self.cur_mut().emit(OpCode::SetGlobal, vreg, k, 0);
                }
                Prep::Table(tr, kr) => {
                    self.cur_mut().emit(OpCode::SetTable, tr, kr, vreg);
                }
            }
        }
        self.cur_mut().free_reg = saved;
        Ok(())
    }

    fn compile_compound_assign(
        &mut self,
        op: BinOp,
        target: &Expr,
        value: &Expr,
    ) -> Result<(), LuauError> {
        enum Kind {
            Local(u32),
            Upval(u32),
            Global(u32),
            Table(u32, u32),
        }
        let saved = self.cur().free_reg;
        let old_reg = self.cur_mut().alloc_reg(1);
        let kind = match &target.kind {
            ExprKind::Name { name, local_id, .. } => {
                if let Some(lid) = local_id {
                    if let Some(r) = self.cur().find_local(*lid) {
                        self.cur_mut().emit(OpCode::GetLocal, old_reg, r, 0);
                        Kind::Local(r)
                    } else {
                        let uv = self.resolve_upval(*lid).unwrap();
                        self.cur_mut().emit(OpCode::GetUpval, old_reg, uv, 0);
                        Kind::Upval(uv)
                    }
                } else {
                    let k = self.cur_mut().const_str(name.as_bytes());
                    self.cur_mut().emit(OpCode::GetGlobal, old_reg, k, 0);
                    Kind::Global(k)
                }
            }
            ExprKind::Field { table, field } => {
                let treg = self.cur_mut().alloc_reg(1);
                self.compile_expr(table, treg)?;
                let kreg = self.cur_mut().alloc_reg(1);
                let k = self.cur_mut().const_str(field.as_bytes());
                self.cur_mut().emit(OpCode::LoadK, kreg, k, 0);
                self.cur_mut().emit(OpCode::GetTable, old_reg, treg, kreg);
                Kind::Table(treg, kreg)
            }
            ExprKind::Index { table, key } => {
                let treg = self.cur_mut().alloc_reg(1);
                self.compile_expr(table, treg)?;
                let kreg = self.cur_mut().alloc_reg(1);
                self.compile_expr(key, kreg)?;
                self.cur_mut().emit(OpCode::GetTable, old_reg, treg, kreg);
                Kind::Table(treg, kreg)
            }
            _ => {
                return Err(LuauError::new(
                    "invalid compound assignment target",
                    target.span.line,
                    target.span.col,
                ));
            }
        };

        let rhs_reg = self.cur_mut().alloc_reg(1);
        self.compile_expr(value, rhs_reg)?;
        let res_reg = self.cur_mut().alloc_reg(1);
        if op == BinOp::Concat {
            let cbase = self.cur_mut().alloc_reg(2);
            self.cur_mut().emit(OpCode::Move, cbase, old_reg, 0);
            self.cur_mut().emit(OpCode::Move, cbase + 1, rhs_reg, 0);
            self.cur_mut().emit(OpCode::Concat, res_reg, cbase, cbase + 1);
        } else {
            self.cur_mut().emit(arith_op(op), res_reg, old_reg, rhs_reg);
        }

        match kind {
            Kind::Local(r) => {
                self.cur_mut().emit(OpCode::SetLocal, r, res_reg, 0);
            }
            Kind::Upval(u) => {
                self.cur_mut().emit(OpCode::SetUpval, res_reg, u, 0);
            }
            Kind::Global(k) => {
                self.cur_mut().emit(OpCode::SetGlobal, res_reg, k, 0);
            }
            Kind::Table(tr, kr) => {
                self.cur_mut().emit(OpCode::SetTable, tr, kr, res_reg);
            }
        }
        self.cur_mut().free_reg = saved;
        Ok(())
    }

    fn compile_expr_list_fixed(
        &mut self,
        exprs: &[Expr],
        base: u32,
        want: u32,
    ) -> Result<(), LuauError> {
        if want == 0 {
            for e in exprs {
                let tmp = self.cur_mut().alloc_reg(1);
                self.compile_expr(e, tmp)?;
                self.cur_mut().free_reg = tmp;
            }
            return Ok(());
        }
        let n = exprs.len() as u32;
        for (idx, e) in exprs.iter().enumerate() {
            let i = idx as u32;
            let is_last = i + 1 == n;
            if i < want {
                if is_last && is_multiret(e) && want - i > 1 {
                    self.compile_multiret(e, base + i, want - i)?;
                    return Ok(());
                }
                self.compile_expr(e, base + i)?;
            } else {
                let tmp = self.cur_mut().alloc_reg(1);
                self.compile_expr(e, tmp)?;
                self.cur_mut().free_reg = tmp;
            }
        }
        if n < want {
            self.cur_mut().emit(OpCode::LoadNil, base + n, want - n - 1, 0);
        }
        Ok(())
    }

    fn compile_expr_list_open(&mut self, exprs: &[Expr], base: u32) -> Result<bool, LuauError> {
        let n = exprs.len() as u32;
        if n == 0 {
            return Ok(false);
        }
        if self.cur().free_reg < base + n {
            let need = (base + n) - self.cur().free_reg;
            self.cur_mut().alloc_reg(need);
        }
        for (idx, e) in exprs.iter().enumerate() {
            let i = idx as u32;
            if i + 1 == n && is_multiret(e) {
                self.compile_multiret(e, base + i, 0)?;
                return Ok(true);
            }
            self.compile_expr(e, base + i)?;
        }
        Ok(false)
    }

    fn compile_multiret(&mut self, expr: &Expr, dst: u32, nresults: u32) -> Result<(), LuauError> {
        if matches!(expr.kind, ExprKind::Vararg) {
            let b = if nresults == 0 { 0 } else { nresults + 1 };
            self.cur_mut().emit(OpCode::Vararg, dst, b, 0);
            return Ok(());
        }
        self.compile_call(expr, dst, nresults, false)
    }

    fn compile_call(
        &mut self,
        expr: &Expr,
        base: u32,
        nresults: u32,
        is_tail: bool,
    ) -> Result<(), LuauError> {
        let saved = self.cur().free_reg;
        if self.cur().free_reg <= base {
            let need = (base - self.cur().free_reg) + 1;
            self.cur_mut().alloc_reg(need);
        }
        let b = match &expr.kind {
            ExprKind::Call { func, args } => {
                self.compile_expr(func, base)?;
                let arg_base = base + 1;
                if self.cur().free_reg < arg_base {
                    let need = arg_base - self.cur().free_reg;
                    self.cur_mut().alloc_reg(need);
                }
                let is_open = self.compile_expr_list_open(args, arg_base)?;
                if is_open {
                    0
                } else {
                    args.len() as u32 + 1
                }
            }
            ExprKind::MethodCall { obj, method, args } => {
                let self_reg = base + 1;
                if self.cur().free_reg <= self_reg {
                    let need = (self_reg - self.cur().free_reg) + 1;
                    self.cur_mut().alloc_reg(need);
                }
                self.compile_expr(obj, self_reg)?;
                let kreg = self.cur_mut().alloc_reg(1);
                let k = self.cur_mut().const_str(method.as_bytes());
                self.cur_mut().emit(OpCode::LoadK, kreg, k, 0);
                self.cur_mut().emit(OpCode::GetTable, base, self_reg, kreg);
                self.cur_mut().free_reg = base + 2;
                let arg_base = base + 2;
                let is_open = self.compile_expr_list_open(args, arg_base)?;
                if is_open {
                    0
                } else {
                    args.len() as u32 + 2
                }
            }
            _ => {
                return Err(LuauError::new(
                    "expected call expression",
                    expr.span.line,
                    expr.span.col,
                ));
            }
        };

        if is_tail {
            self.cur_mut().emit(OpCode::TailCall, base, b, 0);
        } else {
            let c = if nresults == 0 { 0 } else { nresults + 1 };
            self.cur_mut().emit(OpCode::Call, base, b, c);
        }
        self.cur_mut().free_reg = saved;
        Ok(())
    }

    fn compile_expr(&mut self, expr: &Expr, dst: u32) -> Result<(), LuauError> {
        let saved = self.cur().free_reg;
        if self.cur().free_reg <= dst {
            let need = (dst - self.cur().free_reg) + 1;
            self.cur_mut().alloc_reg(need);
        }

        match &expr.kind {
            ExprKind::Nil => {
                self.cur_mut().emit(OpCode::LoadNil, dst, 0, 0);
            }
            ExprKind::Bool(v) => {
                self.cur_mut()
                    .emit(OpCode::LoadBool, dst, u32::from(*v), 0);
            }
            ExprKind::Num(v) => {
                let k = self.cur_mut().const_num(*v);
                self.cur_mut().emit(OpCode::LoadK, dst, k, 0);
            }
            ExprKind::Str(b) => {
                let k = self.cur_mut().const_str(b);
                self.cur_mut().emit(OpCode::LoadK, dst, k, 0);
            }
            ExprKind::Vararg => {
                self.cur_mut().emit(OpCode::Vararg, dst, 2, 0);
            }
            ExprKind::Name { name, local_id, .. } => {
                if let Some(lid) = local_id {
                    if let Some(r) = self.cur().find_local(*lid) {
                        self.cur_mut().emit(OpCode::GetLocal, dst, r, 0);
                    } else {
                        let uv = self.resolve_upval(*lid).unwrap();
                        self.cur_mut().emit(OpCode::GetUpval, dst, uv, 0);
                    }
                } else {
                    let k = self.cur_mut().const_str(name.as_bytes());
                    self.cur_mut().emit(OpCode::GetGlobal, dst, k, 0);
                }
            }
            ExprKind::Unary { op, operand } => {
                let r = self.cur_mut().alloc_reg(1);
                self.compile_expr(operand, r)?;
                let opc = match op {
                    UnaryOp::Neg => OpCode::Unm,
                    UnaryOp::Not => OpCode::Not,
                    UnaryOp::Len => OpCode::Len,
                };
                self.cur_mut().emit(opc, dst, r, 0);
            }
            ExprKind::Binary { op, left, right } => {
                self.compile_binop(*op, left, right, dst)?;
            }
            ExprKind::Field { table, field } => {
                let treg = self.cur_mut().alloc_reg(1);
                self.compile_expr(table, treg)?;
                let kreg = self.cur_mut().alloc_reg(1);
                let k = self.cur_mut().const_str(field.as_bytes());
                self.cur_mut().emit(OpCode::LoadK, kreg, k, 0);
                self.cur_mut().emit(OpCode::GetTable, dst, treg, kreg);
            }
            ExprKind::Index { table, key } => {
                let treg = self.cur_mut().alloc_reg(1);
                self.compile_expr(table, treg)?;
                let kreg = self.cur_mut().alloc_reg(1);
                self.compile_expr(key, kreg)?;
                self.cur_mut().emit(OpCode::GetTable, dst, treg, kreg);
            }
            ExprKind::Call { .. } | ExprKind::MethodCall { .. } => {
                let cbase = self.cur_mut().alloc_reg(1);
                self.compile_call(expr, cbase, 1, false)?;
                if cbase != dst {
                    self.cur_mut().emit(OpCode::Move, dst, cbase, 0);
                }
            }
            ExprKind::Table(fields) => {
                self.compile_table(fields, dst)?;
            }
            ExprKind::Func(fb) => {
                self.compile_closure(fb, dst)?;
            }
            ExprKind::IfExpr {
                branches,
                else_expr,
            } => {
                let mut end_jmps = Vec::new();
                for (c, v) in branches {
                    let creg = self.cur_mut().alloc_reg(1);
                    self.compile_expr(c, creg)?;
                    let skip = self.cur_mut().emit(OpCode::JmpIfNot, creg, 0, 0);
                    self.cur_mut().free_reg = creg;
                    self.compile_expr(v, dst)?;
                    end_jmps.push(self.cur_mut().emit(OpCode::Jmp, 0, 0, 0));
                    let pc = self.cur().next_pc();
                    self.cur_mut().patch_jmp(skip, pc);
                }
                self.compile_expr(else_expr, dst)?;
                let end_pc = self.cur().next_pc();
                for j in end_jmps {
                    self.cur_mut().patch_jmp(j, end_pc);
                }
            }
            ExprKind::InterpStr(parts) => {
                self.compile_interp(parts, dst)?;
            }
        }

        self.cur_mut().free_reg = saved;
        Ok(())
    }

    fn compile_binop(
        &mut self,
        op: BinOp,
        left: &Expr,
        right: &Expr,
        dst: u32,
    ) -> Result<(), LuauError> {
        if op == BinOp::And {
            self.compile_expr(left, dst)?;
            let j = self.cur_mut().emit(OpCode::JmpIfNot, dst, 0, 0);
            self.compile_expr(right, dst)?;
            let pc = self.cur().next_pc();
            self.cur_mut().patch_jmp(j, pc);
            return Ok(());
        }
        if op == BinOp::Or {
            self.compile_expr(left, dst)?;
            let j = self.cur_mut().emit(OpCode::JmpIf, dst, 0, 0);
            self.compile_expr(right, dst)?;
            let pc = self.cur().next_pc();
            self.cur_mut().patch_jmp(j, pc);
            return Ok(());
        }
        if op == BinOp::Concat {
            fn collect<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
                if let ExprKind::Binary {
                    op: BinOp::Concat,
                    left,
                    right,
                } = &e.kind
                {
                    collect(left, out);
                    collect(right, out);
                } else {
                    out.push(e);
                }
            }
            let mut chain = Vec::new();
            collect(left, &mut chain);
            collect(right, &mut chain);
            let n = chain.len() as u32;
            let base = self.cur_mut().alloc_reg(n);
            for (i, part) in chain.iter().enumerate() {
                self.compile_expr(part, base + i as u32)?;
            }
            self.cur_mut().emit(OpCode::Concat, dst, base, base + n - 1);
            return Ok(());
        }

        let lreg = self.cur_mut().alloc_reg(1);
        self.compile_expr(left, lreg)?;
        let rreg = self.cur_mut().alloc_reg(1);
        self.compile_expr(right, rreg)?;

        match op {
            BinOp::Add
            | BinOp::Sub
            | BinOp::Mul
            | BinOp::Div
            | BinOp::IDiv
            | BinOp::Mod
            | BinOp::Pow => {
                self.cur_mut().emit(arith_op(op), dst, lreg, rreg);
            }
            BinOp::Eq => {
                self.cur_mut().emit(OpCode::Eq, dst, lreg, rreg);
            }
            BinOp::Ne => {
                self.cur_mut().emit(OpCode::Eq, dst, lreg, rreg);
                self.cur_mut().emit(OpCode::Not, dst, dst, 0);
            }
            BinOp::Lt => {
                self.cur_mut().emit(OpCode::Lt, dst, lreg, rreg);
            }
            BinOp::Le => {
                self.cur_mut().emit(OpCode::Le, dst, lreg, rreg);
            }
            BinOp::Gt => {
                self.cur_mut().emit(OpCode::Lt, dst, rreg, lreg);
            }
            BinOp::Ge => {
                self.cur_mut().emit(OpCode::Le, dst, rreg, lreg);
            }
            BinOp::And | BinOp::Or | BinOp::Concat => unreachable!(),
        }
        Ok(())
    }

    fn compile_table(
        &mut self,
        fields: &[crate::ast::TableField],
        dst: u32,
    ) -> Result<(), LuauError> {
        self.cur_mut().emit(OpCode::NewTable, dst, 0, 0);
        let mut arr_batch: Vec<&Expr> = Vec::new();
        let mut batch_num = 1u32;
        const BATCH_SIZE: usize = 50;

        let flush = |this: &mut Self,
                     batch: &mut Vec<&Expr>,
                     bnum: &mut u32,
                     is_open: bool|
         -> Result<(), LuauError> {
            if batch.is_empty() {
                return Ok(());
            }
            let saved = this.cur().free_reg;
            let n = batch.len() as u32;
            let tbase = this.cur_mut().alloc_reg(1 + n);
            this.cur_mut().emit(OpCode::Move, tbase, dst, 0);
            for (idx, item) in batch.iter().enumerate() {
                let i = idx as u32;
                if is_open && i + 1 == n {
                    this.compile_multiret(item, tbase + 1 + i, 0)?;
                } else {
                    this.compile_expr(item, tbase + 1 + i)?;
                }
            }
            this.cur_mut()
                .emit(OpCode::SetList, tbase, if is_open { 0 } else { n }, *bnum);
            *bnum += 1;
            batch.clear();
            this.cur_mut().free_reg = saved;
            Ok(())
        };

        let n_fields = fields.len();
        for (idx, f) in fields.iter().enumerate() {
            if let Some(key) = &f.key {
                let saved = self.cur().free_reg;
                let kreg = self.cur_mut().alloc_reg(1);
                self.compile_expr(key, kreg)?;
                let vreg = self.cur_mut().alloc_reg(1);
                self.compile_expr(&f.value, vreg)?;
                self.cur_mut().emit(OpCode::SetTable, dst, kreg, vreg);
                self.cur_mut().free_reg = saved;
            } else {
                let is_last = idx + 1 == n_fields;
                arr_batch.push(&f.value);
                if is_last && is_multiret(&f.value) {
                    flush(self, &mut arr_batch, &mut batch_num, true)?;
                } else if arr_batch.len() == BATCH_SIZE {
                    flush(self, &mut arr_batch, &mut batch_num, false)?;
                }
            }
        }
        flush(self, &mut arr_batch, &mut batch_num, false)?;
        Ok(())
    }

    fn compile_interp(&mut self, parts: &[InterpPart], dst: u32) -> Result<(), LuauError> {
        let non_empty: Vec<&InterpPart> = parts
            .iter()
            .filter(|p| !matches!(p, InterpPart::Literal(b) if b.is_empty()))
            .collect();
        if non_empty.is_empty() {
            let k = self.cur_mut().const_str(b"");
            self.cur_mut().emit(OpCode::LoadK, dst, k, 0);
            return Ok(());
        }
        let n = non_empty.len() as u32;
        let base = self.cur_mut().alloc_reg(n);
        let ts_k = self.cur_mut().const_str(b"tostring");
        for (idx, part) in non_empty.iter().enumerate() {
            let i = idx as u32;
            match part {
                InterpPart::Literal(b) => {
                    let k = self.cur_mut().const_str(b);
                    self.cur_mut().emit(OpCode::LoadK, base + i, k, 0);
                }
                InterpPart::Expr(e) => {
                    let cbase = self.cur_mut().alloc_reg(2);
                    self.cur_mut().emit(OpCode::GetGlobal, cbase, ts_k, 0);
                    self.compile_expr(e, cbase + 1)?;
                    self.cur_mut().emit(OpCode::Call, cbase, 2, 2);
                    self.cur_mut().emit(OpCode::Move, base + i, cbase, 0);
                    self.cur_mut().free_reg = cbase;
                }
            }
        }
        if n == 1 {
            self.cur_mut().emit(OpCode::Move, dst, base, 0);
        } else {
            self.cur_mut().emit(OpCode::Concat, dst, base, base + n - 1);
        }
        Ok(())
    }

    fn compile_closure(&mut self, fb: &FuncBody, dst: u32) -> Result<(), LuauError> {
        let fs = FuncState::new(fb.params.len() as u32, fb.is_vararg);
        self.stack.push(fs);
        for &pid in &fb.param_ids {
            self.cur_mut().declare_local(pid, None);
        }
        self.compile_stmts(&fb.body)?;
        self.cur_mut().emit_close_to_depth(0, 1);
        self.cur_mut().emit(OpCode::Return, 1, 1, 0);
        let child = self.stack.pop().unwrap().proto;
        self.cur_mut().proto.protos.push(child);
        let pidx = self.cur().proto.protos.len() as u32;
        self.cur_mut().emit(OpCode::Closure, dst, pidx, 0);
        Ok(())
    }
}

pub fn compile_chunk(chunk: &Chunk) -> Result<Proto, LuauError> {
    let mut comp = Compiler::new();
    comp.stack.push(FuncState::new(0, true));
    comp.compile_stmts(&chunk.body)?;
    comp.cur_mut().emit_close_to_depth(0, 1);
    comp.cur_mut().emit(OpCode::Return, 1, 1, 0);
    Ok(comp.stack.pop().unwrap().proto)
}
