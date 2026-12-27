//! The only module in the crate allowed to touch `unsafe` or OS-specific
//! APIs. Everything above this layer talks to the `PlatformProcess` trait
//! and never sees a raw syscall.

use crate::error::Result;
use crate::types::Address;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "linux")]
pub use linux::LinuxProcess as NativeProcess;
#[cfg(windows)]
pub use windows::WindowsProcess as NativeProcess;

#[derive(Debug, Clone)]
pub struct MemoryRegion {
    pub base: Address,
    /// Allocation/module base when the operating system exposes it.
    pub module_base: Option<Address>,
    pub size: usize,
    pub readable: bool,
    pub writable: bool,
    pub executable: bool,
    /// Module/mapping name, when the OS reports one (e.g. the .exe/.so path).
    pub name: Option<String>,
}

/// The one trait every OS backend implements. Kept deliberately small:
/// read bytes, write bytes, list regions, find a process. Everything else
/// (typed fields, struct maps, pointer chains, scanning) is built on top
/// of this and is identical on every platform.
pub trait PlatformProcess: Sized {
    fn attach_by_pid(pid: u32) -> Result<Self>;
    fn attach_by_name(name: &str) -> Result<Self>;
    fn pid(&self) -> u32;
    fn pointer_width(&self) -> usize {
        std::mem::size_of::<usize>()
    }
    fn read(&self, addr: Address, buf: &mut [u8]) -> Result<()>;
    fn write(&self, addr: Address, data: &[u8]) -> Result<()>;
    fn regions(&self) -> Result<Vec<MemoryRegion>>;

    fn read_vec(&self, addr: Address, len: usize) -> Result<Vec<u8>> {
        let mut buf = vec![0u8; len];
        self.read(addr, &mut buf)?;
        Ok(buf)
    }

    /// Base address of the named module/mapping (first match), used to
    /// anchor signature scans and to resolve `Map::target.module`.
    fn module_base(&self, module_name: &str) -> Result<Address> {
        let regions = self.regions()?;
        regions
            .into_iter()
            .find(|r| {
                r.name
                    .as_deref()
                    .map(|n| n.ends_with(module_name))
                    .unwrap_or(false)
            })
            .map(|r| r.module_base.unwrap_or(r.base))
            .ok_or_else(|| {
                crate::error::KernError::Platform(format!(
                    "module not found in target process: {module_name}"
                ))
            })
    }
}
