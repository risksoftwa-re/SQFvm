//! Commands that reach outside the script: logging, files, preprocessing,
//! time and the SQF-VM specific commands ending in `__`.

mod files;
mod localize;
mod system;

pub use files::{Files, Includes};

use sqf_vm::Registry;

pub fn register(r: &mut Registry) {
    files::register(r);
    localize::register(r);
    system::register(r);
}
