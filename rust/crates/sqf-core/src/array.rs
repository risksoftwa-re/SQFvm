use std::rc::Rc;

use crate::Value;

/// The items of a script array.
///
/// Freeing is iterative: a script can nest arrays a million deep, and the
/// default recursive drop would overflow the native stack.
#[derive(Debug, Clone, Default)]
pub struct ArrayData(Vec<Value>);

impl std::ops::Deref for ArrayData {
    type Target = Vec<Value>;
    fn deref(&self) -> &Vec<Value> {
        &self.0
    }
}

impl std::ops::DerefMut for ArrayData {
    fn deref_mut(&mut self) -> &mut Vec<Value> {
        &mut self.0
    }
}

impl From<Vec<Value>> for ArrayData {
    fn from(items: Vec<Value>) -> Self {
        ArrayData(items)
    }
}

impl Drop for ArrayData {
    fn drop(&mut self) {
        if self.0.iter().any(is_container) {
            dismantle(std::mem::take(&mut self.0));
        }
    }
}

pub(crate) fn is_container(value: &Value) -> bool {
    matches!(value, Value::Array(_) | Value::HashMap(_))
}

/// Frees values without recursing into the containers they own alone.
pub(crate) fn dismantle(mut pending: Vec<Value>) {
    while let Some(value) = pending.pop() {
        match value {
            Value::Array(a) => {
                if let Some(cell) = Rc::into_inner(a) {
                    pending.append(&mut cell.into_inner().0);
                }
            }
            Value::HashMap(m) => {
                if let Some(cell) = Rc::into_inner(m) {
                    pending.extend(cell.into_inner().drain(..).map(|(_, v)| v));
                }
            }
            _ => {}
        }
    }
}
