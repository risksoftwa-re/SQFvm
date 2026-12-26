//! Arrays and hash maps. Commands that run a block per element live in
//! `sqf-cmds-flow`.

mod array;
mod hashmap;

use sqf_vm::Registry;

pub fn register(r: &mut Registry) {
    array::register(r);
    hashmap::register(r);
}
