use crate::Value;
use std::rc::Rc;

/// Keys a script HashMap accepts. Strings are case sensitive.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Number(u32),
    Bool(bool),
    String(Rc<str>),
    Array(Vec<Key>),
}

/// A script HashMap. Insertion ordered, so printing and iteration are
/// deterministic.
#[derive(Debug, Clone, Default)]
pub struct Map {
    entries: indexmap::IndexMap<Key, Value>,
    /// No new keys.
    pub sealed: bool,
    /// Read only (`compileFinal`).
    pub frozen: bool,
    pub no_copy: bool,
}

impl std::ops::Deref for Map {
    type Target = indexmap::IndexMap<Key, Value>;
    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl std::ops::DerefMut for Map {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.entries
    }
}

impl FromIterator<(Key, Value)> for Map {
    fn from_iter<I: IntoIterator<Item = (Key, Value)>>(items: I) -> Self {
        Map { entries: items.into_iter().collect(), ..Map::default() }
    }
}

impl Key {
    pub fn from_value(value: &Value) -> Option<Key> {
        Self::at_depth(value, 16)
    }

    fn at_depth(value: &Value, depth: u32) -> Option<Key> {
        Some(match value {
            // -0.0 and 0.0 are the same key.
            Value::Number(n) => Key::Number(if *n == 0.0 { 0 } else { n.to_bits() }),
            Value::Bool(b) => Key::Bool(*b),
            Value::String(s) => Key::String(s.clone()),
            Value::Array(a) if depth > 0 => {
                Key::Array(a.borrow().iter().map(|v| Key::at_depth(v, depth - 1)).collect::<Option<_>>()?)
            }
            _ => return None,
        })
    }

    pub fn to_value(&self) -> Value {
        match self {
            Key::Number(bits) => Value::Number(f32::from_bits(*bits)),
            Key::Bool(b) => Value::Bool(*b),
            Key::String(s) => Value::String(s.clone()),
            Key::Array(a) => Value::array(a.iter().map(Key::to_value).collect()),
        }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        if self.entries.values().any(crate::array::is_container) {
            crate::array::dismantle(self.entries.drain(..).map(|(_, v)| v).collect());
        }
    }
}
