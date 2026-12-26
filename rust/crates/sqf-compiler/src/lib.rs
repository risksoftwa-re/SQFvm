//! Turns source text into [`Code`]: parse, then flatten the tree to stack
//! bytecode.

use std::rc::Rc;

use sqf_core::{CmdId, Code, Error, Instr, Symbol, Value};
use sqf_syntax::{Block, Expr, Operators, Statement, StatementKind};

/// What the compiler needs from the command registry.
pub trait Commands: Operators {
    /// `name` is lower case and is a command according to [`Operators`].
    fn id(&self, name: &str) -> Option<CmdId>;
}

pub fn compile(source: &str, commands: &dyn Commands) -> Result<Code, Error> {
    let block = sqf_syntax::parse(source, commands).map_err(|e| Error::new(format!("parse error: {e}")))?;
    compile_block(&block, commands)
}

fn compile_block(block: &Block, commands: &dyn Commands) -> Result<Code, Error> {
    let mut emitter = Emitter { code: Code::empty(), commands, line: 0 };
    for (index, statement) in block.statements.iter().enumerate() {
        if index > 0 {
            emitter.emit(Instr::Clear);
        }
        emitter.statement(statement)?;
    }
    emitter.code.source = block.source.clone();
    Ok(emitter.code)
}

struct Emitter<'a> {
    code: Code,
    commands: &'a dyn Commands,
    line: u32,
}

impl Emitter<'_> {
    fn emit(&mut self, instruction: Instr) {
        self.code.instructions.push(instruction);
        self.code.lines.push(self.line);
    }

    fn id(&self, name: &str) -> Result<CmdId, Error> {
        self.commands.id(name).ok_or_else(|| Error::new(format!("unknown command {name}")))
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), Error> {
        self.line = statement.line;
        match &statement.kind {
            StatementKind::Assign { name, private, value } => {
                self.expression(value)?;
                let symbol = Symbol::new(name);
                self.emit(match (private, name.starts_with('_')) {
                    (true, _) => Instr::AssignLocal(symbol),
                    (false, true) => Instr::Assign(symbol),
                    (false, false) => Instr::AssignGlobal(symbol),
                });
            }
            StatementKind::Expr(expr) => self.expression(expr)?,
        }
        Ok(())
    }

    fn expression(&mut self, expr: &Expr) -> Result<(), Error> {
        match expr {
            Expr::Number(n) => self.emit(Instr::Push(Value::Number(*n))),
            Expr::String(s) => self.emit(Instr::Push(Value::from(s.as_str()))),
            Expr::Code(block) => {
                let code = compile_block(block, self.commands)?;
                self.emit(Instr::Push(Value::Code(Rc::new(code))));
            }
            Expr::Array(items) => {
                for item in items {
                    self.expression(item)?;
                }
                self.emit(Instr::MakeArray(items.len() as u32));
            }
            Expr::Variable(name) => {
                let symbol = Symbol::new(name);
                self.emit(if name.starts_with('_') { Instr::Local(symbol) } else { Instr::Global(symbol) });
            }
            Expr::Nular(name) => {
                let id = self.id(name)?;
                self.emit(Instr::Nular(id));
            }
            Expr::Unary(name, right) => {
                self.expression(right)?;
                let id = self.id(name)?;
                self.emit(Instr::Unary(id));
            }
            Expr::Binary(name, left, right) => {
                self.expression(left)?;
                self.expression(right)?;
                let id = self.id(name)?;
                self.emit(Instr::Binary(id));
            }
        }
        Ok(())
    }
}
