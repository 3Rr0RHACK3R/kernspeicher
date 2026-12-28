//! Integration test exercising the real `process_vm_readv` syscall path
//! against a live child process, not just in-process logic. Confirms we
//! can find a running process by name, locate its module base, and read
//! its actual ELF header straight out of another process's address space.

#![cfg(target_os = "linux")]

use kernspeicher_lib::{platform::linux::LinuxProcess, platform::PlatformProcess, types::Address};
use std::process::{Child, Command};
use std::time::Duration;

struct Killable(Child);
impl Drop for Killable {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn reads_live_elf_header_from_another_process() {
    let child = Command::new("/bin/sleep")
        .arg("30")
        .spawn()
        .expect("spawning /bin/sleep");
    let pid = child.id();
    let _guard = Killable(child);

    // Give the kernel a moment to finish exec() and populate /proc/<pid>/maps.
    std::thread::sleep(Duration::from_millis(50));

    let proc = LinuxProcess::attach_by_pid(pid).expect("attach_by_pid");
    assert_eq!(proc.pid(), pid);

    let base = proc
        .module_base("sleep")
        .expect("module_base for sleep binary");
    assert!(!base.is_null_for_test());

    let header = proc.read_vec(base, 4).expect("read ELF header bytes");
    assert_eq!(
        header,
        [0x7F, b'E', b'L', b'F'],
        "live-read bytes should be the ELF magic"
    );

    // Also sanity-check attach-by-name resolves to the same process.
    let by_name = LinuxProcess::attach_by_name("sleep").expect("attach_by_name");
    assert_eq!(by_name.pid(), pid);
}

trait NotNullHelper {
    fn is_null_for_test(&self) -> bool;
}
impl NotNullHelper for Address {
    fn is_null_for_test(&self) -> bool {
        self.0 == 0
    }
}
