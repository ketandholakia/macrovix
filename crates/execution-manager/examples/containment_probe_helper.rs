//! Test-only non-network parent+descendant process helper for Job Object containment qualification.
//! Never packaged or exposed as a production capability.

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--grandchild") {
        if let Some(ready_path) = args.get(2) {
            let _ = std::fs::write(
                format!("{ready_path}.grandchild"),
                format!("{}", std::process::id()),
            );
        }
        std::thread::sleep(Duration::from_secs(30));
        return;
    }
    if args.get(1).map(String::as_str) == Some("--child") {
        let exe = std::env::current_exe().expect("current_exe");
        let ready_path = args.get(2).cloned();
        let mut gcmd = std::process::Command::new(exe);
        gcmd.arg("--grandchild");
        if let Some(ref p) = ready_path {
            gcmd.arg(p);
        }
        let mut grandchild = gcmd.spawn().expect("spawn grandchild probe");
        if let Some(ref p) = ready_path {
            let _ = std::fs::write(
                format!("{p}.child"),
                format!("{},{}", std::process::id(), grandchild.id()),
            );
        }
        std::thread::sleep(Duration::from_secs(30));
        let _ = grandchild.kill();
        let _ = grandchild.wait();
        return;
    }

    let exe = std::env::current_exe().expect("current_exe");
    let ready_path = args.get(1).cloned();
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("--child");
    if let Some(ref p) = ready_path {
        cmd.arg(p);
    }
    let mut child = cmd.spawn().expect("spawn child probe");
    if let Some(ref p) = ready_path {
        let _ = std::fs::write(
            p,
            format!(
                "{{\"parentPid\":{},\"childPid\":{}}}",
                std::process::id(),
                child.id()
            ),
        );
    }
    std::thread::sleep(Duration::from_secs(30));
    let _ = child.kill();
    let _ = child.wait();
}
