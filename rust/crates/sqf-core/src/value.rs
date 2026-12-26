use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use crate::{ArrayData, Code, Map};

pub type Array = Rc<RefCell<ArrayData>>;

/// A script value. Cloning is cheap: everything but numbers and booleans is
/// reference counted, and arrays and hash maps are shared as in the game.
#[derive(Debug, Clone, Default)]
pub enum Value {
    #[default]
    Nil,
    Number(f32),
    Bool(bool),
    String(Rc<str>),
    Array(Array),
    Code(Rc<Code>),
    HashMap(Rc<RefCell<Map>>),
    /// Types owned by a command library (config, script handle, `if`, ...).
    Object(Rc<dyn Extension>),
}

/// A value type defined outside this crate.
pub trait Extension: Any + std::fmt::Debug {
    fn value_type(&self) -> Type;
    /// What `str` returns.
    fn format(&self) -> String;
    fn equals(&self, other: &dyn Extension) -> bool;
    fn as_any(&self) -> &dyn Any;
}

macro_rules! types {
    ($($variant:ident => $name:literal),* $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Type { $($variant),* }

        impl Type {
            /// The name `typeName` returns.
            pub fn name(self) -> &'static str {
                match self { $(Type::$variant => $name),* }
            }
        }
    };
}

types! {
    Nothing => "NOTHING",
    Number => "SCALAR",
    Bool => "BOOL",
    String => "STRING",
    Array => "ARRAY",
    Code => "CODE",
    HashMap => "HASHMAP",
    Config => "CONFIG",
    Namespace => "NAMESPACE",
    Script => "SCRIPT",
    Side => "SIDE",
    Text => "TEXT",
    Object => "OBJECT",
    Group => "GROUP",
    If => "IF",
    While => "WHILE",
    For => "FOR",
    Switch => "SWITCH",
    Exception => "EXCEPTION",
    With => "WITH",
}

/// A set of types, used to pick a command overload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TypeMask(u32);

impl TypeMask {
    pub const ANY: TypeMask = TypeMask(u32::MAX);
    pub const NOTHING: TypeMask = TypeMask::of(Type::Nothing);
    pub const NUMBER: TypeMask = TypeMask::of(Type::Number);
    pub const BOOL: TypeMask = TypeMask::of(Type::Bool);
    pub const STRING: TypeMask = TypeMask::of(Type::String);
    pub const ARRAY: TypeMask = TypeMask::of(Type::Array);
    pub const CODE: TypeMask = TypeMask::of(Type::Code);
    pub const HASHMAP: TypeMask = TypeMask::of(Type::HashMap);
    pub const CONFIG: TypeMask = TypeMask::of(Type::Config);
    pub const NAMESPACE: TypeMask = TypeMask::of(Type::Namespace);
    pub const SCRIPT: TypeMask = TypeMask::of(Type::Script);
    pub const SIDE: TypeMask = TypeMask::of(Type::Side);
    pub const TEXT: TypeMask = TypeMask::of(Type::Text);
    pub const IF: TypeMask = TypeMask::of(Type::If);
    pub const WHILE: TypeMask = TypeMask::of(Type::While);
    pub const FOR: TypeMask = TypeMask::of(Type::For);
    pub const SWITCH: TypeMask = TypeMask::of(Type::Switch);
    pub const EXCEPTION: TypeMask = TypeMask::of(Type::Exception);
    pub const WITH: TypeMask = TypeMask::of(Type::With);

    pub const fn of(t: Type) -> TypeMask {
        TypeMask(1 << t as u32)
    }

    pub const fn contains(self, t: Type) -> bool {
        self.0 & (1 << t as u32) != 0
    }
}

impl std::ops::BitOr for TypeMask {
    type Output = TypeMask;
    fn bitor(self, other: TypeMask) -> TypeMask {
        TypeMask(self.0 | other.0)
    }
}

impl Value {
    pub fn value_type(&self) -> Type {
        match self {
            Value::Nil => Type::Nothing,
            Value::Number(_) => Type::Number,
            Value::Bool(_) => Type::Bool,
            Value::String(_) => Type::String,
            Value::Array(_) => Type::Array,
            Value::Code(_) => Type::Code,
            Value::HashMap(_) => Type::HashMap,
            Value::Object(o) => o.value_type(),
        }
    }

    pub fn is_nil(&self) -> bool {
        matches!(self, Value::Nil)
    }

    pub fn array(items: Vec<Value>) -> Value {
        Value::Array(Rc::new(RefCell::new(items.into())))
    }

    pub fn hashmap(map: Map) -> Value {
        Value::HashMap(Rc::new(RefCell::new(map)))
    }

    pub fn object(o: impl Extension) -> Value {
        Value::Object(Rc::new(o))
    }

    pub fn downcast<T: Extension>(&self) -> Option<&T> {
        match self {
            Value::Object(o) => o.as_any().downcast_ref(),
            _ => None,
        }
    }

    pub fn as_number(&self) -> Option<f32> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&Array> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_code(&self) -> Option<&Rc<Code>> {
        match self {
            Value::Code(c) => Some(c),
            _ => None,
        }
    }

    /// A copy that shares no array or hash map with `self` (the unary `+`).
    pub fn deep_copy(&self) -> Value {
        self.copy_to_depth(64)
    }

    fn copy_to_depth(&self, depth: u32) -> Value {
        match self {
            Value::Array(a) if depth > 0 => {
                Value::array(a.borrow().iter().map(|v| v.copy_to_depth(depth - 1)).collect())
            }
            Value::HashMap(m) if depth > 0 => {
                Value::hashmap(m.borrow().iter().map(|(k, v)| (k.clone(), v.copy_to_depth(depth - 1))).collect())
            }
            other => other.clone(),
        }
    }

    /// `isEqualTo`: same type and same content, strings case sensitive.
    pub fn equals(&self, other: &Value) -> bool {
        self.equals_to_depth(other, 64)
    }

    fn equals_to_depth(&self, other: &Value, depth: u32) -> bool {
        match (self, other) {
            (Value::Number(a), Value::Number(b)) => a == b,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::String(a), Value::String(b)) => a == b,
            (Value::Array(a), Value::Array(b)) => {
                if Rc::ptr_eq(a, b) {
                    return true;
                }
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len()
                    && (depth == 0 || a.iter().zip(b.iter()).all(|(x, y)| x.equals_to_depth(y, depth - 1)))
            }
            (Value::Code(a), Value::Code(b)) => Rc::ptr_eq(a, b) || a.instructions == b.instructions,
            (Value::HashMap(a), Value::HashMap(b)) => {
                if Rc::ptr_eq(a, b) {
                    return true;
                }
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len()
                    && (depth == 0 || a.iter().all(|(k, v)| b.get(k).is_some_and(|w| v.equals_to_depth(w, depth - 1))))
            }
            (Value::Object(a), Value::Object(b)) => a.equals(b.as_ref()),
            // nil is equal to nothing, itself included.
            _ => false,
        }
    }
}

impl From<f32> for Value {
    fn from(n: f32) -> Self {
        Value::Number(n)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::String(s.into())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::String(s.into())
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Self {
        Value::array(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equality_is_structural_and_nil_is_never_equal() {
        let a = Value::array(vec![Value::from("x"), Value::from(1.0)]);
        assert!(a.equals(&a.deep_copy()));
        assert!(!Value::Nil.equals(&Value::Nil));
        assert!(!Value::from("a").equals(&Value::from("A")));
    }

    #[test]
    fn deeply_nested_containers_can_be_freed() {
        let mut value = Value::array(Vec::new());
        for i in 0..200_000 {
            value = if i % 2 == 0 {
                Value::array(vec![value])
            } else {
                Value::hashmap([(crate::Key::Bool(true), value)].into_iter().collect())
            };
        }
        drop(value);
    }

    #[test]
    fn value_stays_small() {
        assert!(std::mem::size_of::<Value>() <= 24);
    }
}
