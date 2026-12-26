//! Control flow, scopes, variables, exceptions and scripts.

mod branch;
mod loops;
mod scope;
mod script;

use sqf_vm::Registry;

pub fn register(r: &mut Registry) {
    branch::register(r);
    loops::register(r);
    scope::register(r);
    script::register(r);
}
