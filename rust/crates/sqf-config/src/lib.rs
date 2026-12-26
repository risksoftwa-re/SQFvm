//! Config (`config.cpp`) parser and class tree. Input must be preprocessed.

mod parser;
mod tree;

pub use parser::{parse_into, Error};
pub use tree::{Config, ConfigValue, NodeId, ROOT};

#[cfg(test)]
mod tests {
    use super::*;

    fn load(source: &str) -> Config {
        let mut config = Config::default();
        parse_into(&mut config, source).unwrap();
        config
    }

    #[test]
    fn inheritance_and_values() {
        let config = load("class A { x = 1; y[] = {1,\"a\",{2}}; }; class B: A { y[] += {3}; };");
        let b = config.child(ROOT, "b").unwrap();
        assert_eq!(config.value(config.child(b, "X").unwrap()), Some(&ConfigValue::Number(1.0)));
        let Some(ConfigValue::Array(items)) = config.value(config.child(b, "y").unwrap()) else { panic!() };
        assert_eq!(items.len(), 4);
    }

    #[test]
    fn rejects_broken_input() {
        for source in ["value = 1e+;", "value = \"open;", "Class NotAClass {};", "class A {"] {
            assert!(parse_into(&mut Config::default(), source).is_err(), "{source} should not parse");
        }
    }
}
