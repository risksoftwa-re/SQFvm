use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// An interned, case-insensitive name. Comparing two symbols is one integer
/// compare, so variable lookup never touches strings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Symbol(u32);

#[derive(Default)]
struct Interner {
    ids: HashMap<Rc<str>, u32>,
    names: Vec<Rc<str>>,
}

thread_local! {
    static INTERNER: RefCell<Interner> = RefCell::default();
}

impl Symbol {
    pub fn new(name: &str) -> Symbol {
        let lower = name.to_ascii_lowercase();
        INTERNER.with_borrow_mut(|i| {
            if let Some(&id) = i.ids.get(lower.as_str()) {
                return Symbol(id);
            }
            let id = i.names.len() as u32;
            let shared: Rc<str> = lower.into();
            i.ids.insert(shared.clone(), id);
            i.names.push(shared);
            Symbol(id)
        })
    }

    /// The lower-case name.
    pub fn name(self) -> Rc<str> {
        INTERNER.with_borrow(|i| i.names[self.0 as usize].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_case_insensitive() {
        assert_eq!(Symbol::new("_Foo"), Symbol::new("_fOO"));
        assert_eq!(&*Symbol::new("_Foo").name(), "_foo");
    }
}
