//! `put_in_place` on Windows, which won't write over a program that runs.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::{clear_old, put_in_place};

/// Windows won't write over a program that runs: the update sets it aside, the new one goes in
/// its place all the same, and the one that runs goes on until it ends.
#[test]
fn a_program_that_runs_is_put_in_place_on_windows() {
    let dir = std::env::temp_dir().join(format!("openherd-run-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let program = dir.join("openherd.exe");
    let shell = Path::new(&std::env::var_os("SystemRoot").unwrap()).join(r"System32\cmd.exe");
    std::fs::copy(shell, &program).unwrap();
    // It runs until its input ends.
    let mut start = Command::new(&program);
    start.arg("/Q").stdin(Stdio::piped()).stdout(Stdio::null());
    let mut running = start.spawn().unwrap();
    assert!(
        std::fs::write(&program, b"new").is_err(),
        "it can't be written"
    );
    put_in_place(&dir, "openherd.exe", b"new").unwrap();
    assert_eq!(std::fs::read(&program).unwrap(), b"new");
    assert!(
        running.try_wait().unwrap().is_none(),
        "the one that ran goes on"
    );
    let old = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path());
    let old: Vec<_> = old
        .filter(|p| p.to_string_lossy().ends_with(".old"))
        .collect();
    assert_eq!(old.len(), 1, "{old:?}");
    clear_old(&dir);
    assert!(
        running.try_wait().unwrap().is_none(),
        "set aside, it runs on"
    );
    drop(running.stdin.take());
    let _ = running.kill();
    running.wait().unwrap();
    let gone = (0..50).any(|_| {
        clear_old(&dir);
        std::thread::sleep(Duration::from_millis(100));
        !old[0].exists()
    });
    assert!(gone, "and removed once it has ended");
    std::fs::remove_dir_all(&dir).unwrap();
}
