//! Linux backend: `process_vm_readv`/`writev` for memory I/O, `/proc/<pid>/maps`
//! for region enumeration, `/proc/<pid>/comm` + `/proc/*/comm` scan for
//! attach-by-name. No ptrace is used for reading -- only required if a
//! future feature needs to suspend the target for a consistent snapshot.

use super::{MemoryRegion, PlatformProcess};
use crate::error::{KernError, Result};
use crate::types::Address;
use nix::sys::uio::{process_vm_readv, process_vm_writev, RemoteIoVec};
use nix::unistd::Pid;
use std::fs;
use std::io::IoSlice;
use std::io::IoSliceMut;

pub struct LinuxProcess {
    pid: Pid,
}

impl PlatformProcess for LinuxProcess {
    fn attach_by_pid(pid: u32) -> Result<Self> {
        let proc = LinuxProcess {
            pid: Pid::from_raw(pid as i32),
        };
        // Fail fast if the pid doesn't actually exist or isn't readable,
        // rather than succeeding here and erroring confusingly on first read.
        if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
            return Err(KernError::ProcessNotFound(pid.to_string()));
        }
        Ok(proc)
    }

    fn attach_by_name(name: &str) -> Result<Self> {
        for entry in fs::read_dir("/proc")? {
            let entry = entry?;
            let file_name = entry.file_name();
            let Some(pid_str) = file_name.to_str() else {
                continue;
            };
            if !pid_str.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let comm_path = entry.path().join("comm");
            let Ok(comm) = fs::read_to_string(&comm_path) else {
                continue;
            };
            if comm.trim() == name || comm.trim() == name.trim_end_matches(".exe") {
                let pid: u32 = pid_str.parse().expect("digits-only checked above");
                return Self::attach_by_pid(pid);
            }
        }
        Err(KernError::ProcessNotFound(name.to_string()))
    }

    fn pid(&self) -> u32 {
        self.pid.as_raw() as u32
    }

    fn read(&self, addr: Address, buf: &mut [u8]) -> Result<()> {
        let remote = [RemoteIoVec {
            base: addr.0 as usize,
            len: buf.len(),
        }];
        let mut local = [IoSliceMut::new(buf)];
        let n = process_vm_readv(self.pid, &mut local, &remote)
            .map_err(|e| KernError::Platform(format!("process_vm_readv: {e}")))?;
        if n != local[0].len() {
            return Err(KernError::SizeMismatch {
                expected: local[0].len(),
                got: n,
            });
        }
        Ok(())
    }

    fn write(&self, addr: Address, data: &[u8]) -> Result<()> {
        let remote = [RemoteIoVec {
            base: addr.0 as usize,
            len: data.len(),
        }];
        let local = [IoSlice::new(data)];
        let n = process_vm_writev(self.pid, &local, &remote)
            .map_err(|e| KernError::Platform(format!("process_vm_writev: {e}")))?;
        if n != data.len() {
            return Err(KernError::SizeMismatch {
                expected: data.len(),
                got: n,
            });
        }
        Ok(())
    }

    fn regions(&self) -> Result<Vec<MemoryRegion>> {
        let maps = fs::read_to_string(format!("/proc/{}/maps", self.pid))?;
        let mut out = Vec::new();
        for line in maps.lines() {
            // Format: "base-end perms offset dev inode  path"
            let mut parts = line.splitn(6, ' ').filter(|s| !s.is_empty());
            let range = parts.next().unwrap_or_default();
            let perms = parts.next().unwrap_or_default();
            let path = line.splitn(6, ' ').nth(5).map(|s| s.trim().to_string());

            let Some((start_s, end_s)) = range.split_once('-') else {
                continue;
            };
            let (Ok(start), Ok(end)) = (
                u64::from_str_radix(start_s, 16),
                u64::from_str_radix(end_s, 16),
            ) else {
                continue;
            };

            out.push(MemoryRegion {
                base: Address(start),
                module_base: None,
                size: (end - start) as usize,
                readable: perms.as_bytes().first() == Some(&b'r'),
                writable: perms.as_bytes().get(1) == Some(&b'w'),
                executable: perms.as_bytes().get(2) == Some(&b'x'),
                name: path.filter(|p| !p.is_empty()),
            });
        }
        Ok(out)
    }
}
