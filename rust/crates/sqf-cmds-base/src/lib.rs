//! Constants, arithmetic, comparisons, type tests, random numbers and vectors.

mod math;
mod text;
mod types;
mod vector;

use sqf_vm::Registry;

pub fn register(r: &mut Registry) {
    math::register(r);
    text::register(r);
    types::register(r);
    vector::register(r);
}
