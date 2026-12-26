//! Behaviour of the assembled VM, independent of the shared suite.

use sqf_runtime::Runtime;

fn eval(source: &str) -> String {
    let mut runtime = Runtime::default();
    runtime.vm.err = Box::new(std::io::sink());
    runtime.run(source, "").map_or_else(|e| format!("error: {e}"), |v| v.to_string())
}

#[test]
fn control_flow() {
    for (source, expected) in [
        ("private _n = 0; for '_i' from 1 to 10 do { _n = _n + _i }; _n", "55"),
        ("private _i = 0; while { _i < 5 } do { _i = _i + 1 }; _i", "5"),
        ("[1,2,3] apply { _x * _x }", "[1,4,9]"),
        ("{ if (_x == 2) exitWith { 'found' } } forEach [1,2,3]", "\"found\""),
        ("call { if true exitWith { 1 }; 2 }", "1"),
        ("switch 2 do { case 1; case 2: { 'low' }; default { 'high' } }", "\"low\""),
        ("try { throw 'x' } catch { _exception + '!' }", "\"x!\""),
        ("call { scopeName 'a'; call { 7 breakOut 'a' }; 8 }", "7"),
    ] {
        assert_eq!(eval(source), expected, "{source}");
    }
}

#[test]
fn deep_recursion_does_not_use_the_native_stack() {
    assert_eq!(eval("f = { if (_this <= 0) then { 0 } else { (_this - 1) call f } }; 4000 call f"), "0");
    assert!(eval("f = { call f }; call f").contains("stack overflow"));
}

#[test]
fn scheduled_scripts_interleave_and_sleep() {
    let source = "seen = []; private _h = [] spawn { sleep 0.01; seen pushBack 2 }; \
                  seen pushBack 1; waitUntil _h; seen";
    assert_eq!(eval(source), "[1,2]");
}

#[test]
fn hostile_sizes_are_errors() {
    for source in [
        "private _a = []; _a resize 1e9",
        "private _s = 'xxxxxxxxxxxxxxxx'; for '_i' from 1 to 40 do { _s = _s + _s }",
        "private _a = []; _a pushBack _a",
        "private _a = []; _a set [1e9, 1]",
    ] {
        assert!(eval(source).starts_with("error:"), "{source}");
    }
    assert_eq!(eval("private _t = log -1; sleep _t; waitUntil [{ true }, _t]"), "true");
}

#[test]
fn unimplemented_commands_say_so() {
    assert!(eval("setAccTime 2").contains("command not implemented"));
}
