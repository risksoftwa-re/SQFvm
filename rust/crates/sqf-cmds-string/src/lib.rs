//! String commands. Positions and lengths count characters.

mod data;
mod regexp;
mod strings;

use sqf_vm::Registry;

pub fn register(r: &mut Registry) {
    strings::register(r);
    data::register(r);
    regexp::register(r);
}
