//! Classes and values in one arena. Names are case insensitive.

use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(u32);

pub const ROOT: NodeId = NodeId(0);

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigValue {
    Number(f32),
    Text(String),
    Array(Vec<ConfigValue>),
}

#[derive(Debug)]
struct Node {
    name: String,
    parent: NodeId,
    /// The class after `:`.
    base: Option<NodeId>,
    value: Option<ConfigValue>,
    /// In declaration order.
    children: Vec<NodeId>,
    by_name: HashMap<String, NodeId>,
}

impl Node {
    fn new(name: &str, parent: NodeId) -> Node {
        Node { name: name.into(), parent, base: None, value: None, children: Vec::new(), by_name: HashMap::new() }
    }
}

#[derive(Debug)]
pub struct Config {
    nodes: Vec<Node>,
    enums: HashMap<String, f32>,
}

impl Default for Config {
    fn default() -> Self {
        Config { nodes: vec![Node::new("", ROOT)], enums: HashMap::new() }
    }
}

/// Inheritance chains longer than this are cycles.
const MAX_BASES: usize = 256;

impl Config {
    fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0 as usize]
    }

    fn node_mut(&mut self, id: NodeId) -> &mut Node {
        &mut self.nodes[id.0 as usize]
    }

    pub(crate) fn declare_enum(&mut self, name: &str, value: f32) {
        self.enums.insert(name.to_ascii_lowercase(), value);
    }

    pub(crate) fn enum_value(&self, name: &str) -> Option<f32> {
        self.enums.get(&name.to_ascii_lowercase()).copied()
    }

    pub fn name(&self, id: NodeId) -> &str {
        &self.node(id).name
    }

    /// The enclosing class.
    pub fn parent(&self, id: NodeId) -> NodeId {
        self.node(id).parent
    }

    /// The inherited class.
    pub fn base(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).base
    }

    pub fn value(&self, id: NodeId) -> Option<&ConfigValue> {
        self.node(id).value.as_ref()
    }

    pub fn is_class(&self, id: NodeId) -> bool {
        self.node(id).value.is_none()
    }

    pub fn own_child(&self, id: NodeId, name: &str) -> Option<NodeId> {
        self.node(id).by_name.get(&name.to_ascii_lowercase()).copied()
    }

    /// Looks in the class and then in what it inherits.
    pub fn child(&self, id: NodeId, name: &str) -> Option<NodeId> {
        let key = name.to_ascii_lowercase();
        self.bases(id).find_map(|class| self.node(class).by_name.get(&key).copied())
    }

    /// The class itself, then its base, its base's base, and so on.
    pub fn bases(&self, id: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(Some(id), |&at| self.node(at).base).take(MAX_BASES)
    }

    /// Entries declared in the class, without inherited ones.
    pub fn own_children(&self, id: NodeId) -> &[NodeId] {
        &self.node(id).children
    }

    /// Creates the entry, or returns the existing one so files merge.
    pub(crate) fn declare(&mut self, parent: NodeId, name: &str) -> NodeId {
        if let Some(existing) = self.own_child(parent, name) {
            return existing;
        }
        let id = NodeId(self.nodes.len() as u32);
        self.nodes.push(Node::new(name, parent));
        let node = self.node_mut(parent);
        node.children.push(id);
        node.by_name.insert(name.to_ascii_lowercase(), id);
        id
    }

    pub(crate) fn delete(&mut self, parent: NodeId, name: &str) {
        let node = self.node_mut(parent);
        if let Some(id) = node.by_name.remove(&name.to_ascii_lowercase()) {
            node.children.retain(|c| *c != id);
        }
    }

    pub(crate) fn set_value(&mut self, id: NodeId, value: ConfigValue) {
        self.node_mut(id).value = Some(value);
    }

    pub(crate) fn make_class(&mut self, id: NodeId) {
        self.node_mut(id).value = None;
    }

    pub(crate) fn set_base(&mut self, id: NodeId, base: Option<NodeId>) {
        // Refuse cycles.
        let cycle = base.is_some_and(|b| self.bases(b).any(|x| x == id));
        self.node_mut(id).base = if cycle { None } else { base };
    }

    /// Finds the class named after `:`, searching outward from `scope`.
    pub(crate) fn find_base(&self, scope: NodeId, name: &str, except: NodeId) -> Option<NodeId> {
        let mut at = scope;
        loop {
            if let Some(found) = self.child(at, name).filter(|&f| f != except) {
                return Some(found);
            }
            if at == ROOT {
                return None;
            }
            at = self.parent(at);
        }
    }
}
