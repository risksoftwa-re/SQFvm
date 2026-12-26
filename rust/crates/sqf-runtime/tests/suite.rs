//! Runs the project's `tests/` suite, the same files the C++ VM uses, and fails
//! when parity drops. Raise the numbers when more passes.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use sqf_runtime::Runtime;

/// Assertions of `tests/runTests.sqf` that pass.
const PASSING: usize = 862;

#[derive(Clone, Default)]
struct Capture(Rc<RefCell<Vec<u8>>>);

impl Write for Capture {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn tests_directory() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests")
}

fn runtime() -> (Runtime, Capture) {
    let output = Capture::default();
    let mut runtime = Runtime::default();
    runtime.vm.out = Box::new(output.clone());
    runtime.vm.err = Box::new(std::io::sink());
    runtime.vm.options.max_runtime = Some(Duration::from_secs(60));
    runtime.files().add_root(&tests_directory());
    (runtime, output)
}

fn load(runtime: &mut Runtime, name: &str) -> (String, String) {
    runtime.open(&tests_directory().join(name)).unwrap()
}

#[test]
fn sqf_suite_parity() {
    let (mut runtime, output) = runtime();
    let (path, config) = load(&mut runtime, "config.cpp");
    runtime.load_config(&config, &path).unwrap();
    let (path, script) = load(&mut runtime, "runTests.sqf");
    let _ = runtime.run(&script, &path);

    let text = String::from_utf8_lossy(&output.0.borrow()).into_owned();
    let passed = text.lines().filter(|l| l.starts_with("Test  Passed")).count();
    let summary = text.lines().find(|l| l.ends_with("tests passed.")).unwrap_or("no summary line");
    println!("{summary}");
    assert!(passed >= PASSING, "parity dropped: {passed} assertions pass, expected {PASSING}");
    assert!(passed <= PASSING, "parity improved to {passed}: raise PASSING in {}", file!());
}

#[test]
fn invalid_configs_are_rejected() {
    let directory = tests_directory().join("config-invalid");
    let mut checked = 0;
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "cpp") {
            let (mut runtime, _) = runtime();
            let (name, content) = runtime.open(&path).unwrap();
            assert!(runtime.load_config(&content, &name).is_err(), "{name} should be rejected");
            checked += 1;
        }
    }
    assert_eq!(checked, 5);
}

#[test]
fn shared_config_is_accepted() {
    let (mut runtime, _) = runtime();
    let (path, content) = load(&mut runtime, "config-compat/shared.cpp");
    runtime.load_config(&content, &path).unwrap();
}

/// Cut and damaged copies of real inputs must give errors, never a panic. This
/// is a fixed set of cases that runs in seconds, not a fuzzer.
#[test]
fn truncated_inputs_do_not_panic() {
    let (mut runtime, _) = runtime();
    let inputs = ["preprocess/arma3_core.sqf", "sqf/hashmapObject.sqf", "config.cpp"];
    for name in inputs {
        let (path, content) = load(&mut runtime, name);
        for cut in (0..content.len()).step_by(37) {
            let Some(head) = content.get(..cut) else { continue };
            for tail in ["", "\"", "(", "#", "/*", "{[", "\\"] {
                let damaged = format!("{head}{tail}");
                let _ = runtime.compile(&damaged, &path);
                let _ = runtime.load_config(&damaged, &path);
            }
        }
    }
}

#[test]
fn scripts_cannot_read_outside_their_roots() {
    let (mut runtime, _) = runtime();
    for source in ["loadFile '../CMakeLists.txt'", "preprocessFile '../README.md'"] {
        assert!(runtime.run(source, "").is_err(), "{source} must fail");
    }
}
