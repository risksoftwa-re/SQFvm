//! Values, types, interned names, bytecode and errors. Everything above this
//! crate shares these types; nothing here executes anything.

mod array;
mod code;
mod format;
mod hashmap;
mod symbol;
mod value;

pub use array::ArrayData;
pub use code::{CmdId, Code, Instr};
pub use format::{format_number, set_fixed_decimals};
pub use hashmap::{Key, Map};
pub use symbol::Symbol;
pub use value::{Array, Extension, Type, TypeMask, Value};

#[derive(Debug, Clone)]
pub enum Error {
    /// A script error. Only `except__` catches it.
    Runtime(String),
    /// `throw`: caught by `try ... catch` and by `except__`.
    Throw(Value),
}

impl Error {
    pub fn new(message: impl Into<String>) -> Self {
        Error::Runtime(message.into())
    }

    /// The value scripts see as `_exception`.
    pub fn value(&self) -> Value {
        match self {
            Error::Runtime(message) => Value::from(message.as_str()),
            Error::Throw(value) => value.clone(),
        }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Runtime(message) => f.write_str(message),
            Error::Throw(value) => write!(f, "uncaught throw: {value}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;
