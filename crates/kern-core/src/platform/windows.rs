//! Windows backend: OpenProcess + ReadProcessMemory/WriteProcessMemory for
//! I/O, PSAPI for process/module discovery, and VirtualQueryEx for region
//! enumeration. All `unsafe` is confined to this file.

use super::{MemoryRegion, PlatformProcess};
use crate::error::{KernError, Result};
use crate::types::Address;
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INVALID_PARAMETER, HANDLE, HMODULE,
};
use windows_sys::Win32::System::Diagnostics::Debug::{ReadProcessMemory, WriteProcessMemory};
use windows_sys::Win32::System::Memory::{
    VirtualQueryEx, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_READONLY, PAGE_READWRITE, PAGE_WRITECOPY,
};
use windows_sys::Win32::System::ProcessStatus::{
    EnumProcessModules, EnumProcesses, GetModuleBaseNameW, GetModuleFileNameExW,
    GetModuleInformation, MODULEINFO,
};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION,
    PROCESS_VM_READ, PROCESS_VM_WRITE,
};

pub struct WindowsProcess {
    handle: HANDLE,
    write_handle: Mutex<Option<HANDLE>>,
    pid: u32,
}

// SAFETY: a Windows HANDLE from OpenProcess is a kernel object reference. The
// OS serializes operations on it; ownership remains with this wrapper and the
// handle is closed exactly once in Drop.
unsafe impl Send for WindowsProcess {}
unsafe impl Sync for WindowsProcess {}

impl Drop for WindowsProcess {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
        let slot = match self.write_handle.get_mut() {
            Ok(slot) => slot,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(handle) = slot.take() {
            unsafe { CloseHandle(handle) };
        }
    }
}

fn open(pid: u32) -> Result<HANDLE> {
    // Query information is needed by PSAPI/VirtualQueryEx; VM_READ is needed
    // by ReadProcessMemory and the module-name APIs.
    let access = PROCESS_QUERY_INFORMATION | PROCESS_VM_READ;
    let handle = unsafe { OpenProcess(access, 0, pid) };
    if handle == 0 {
        let error = unsafe { GetLastError() };
        return Err(KernError::Platform(format!(
            "OpenProcess failed for pid {pid} (Win32 error {error})"
        )));
    }
    Ok(handle)
}

fn process_image_path(handle: HANDLE) -> std::result::Result<String, u32> {
    // QueryFullProcessImageNameW returns the actual image path for the process
    // represented by this handle. Unlike GetModuleBaseNameW(NULL), it does not
    // rely on the PSAPI main-module shortcut.
    let mut buffer = [0u16; 32768];
    let mut length = buffer.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) };
    if ok == 0 {
        return Err(unsafe { GetLastError() });
    }

    Ok(OsString::from_wide(&buffer[..length as usize])
        .to_string_lossy()
        .into_owned())
}

fn executable_name_matches(image_path: &str, requested: &str) -> bool {
    let basename = |path: &str| {
        path.rsplit(|ch| ch == '\\' || ch == '/')
            .next()
            .unwrap_or(path)
            .to_ascii_lowercase()
    };

    let image_name = basename(image_path);
    let requested_name = basename(requested);
    let image_stem = image_name.strip_suffix(".exe").unwrap_or(&image_name);
    let requested_stem = requested_name
        .strip_suffix(".exe")
        .unwrap_or(&requested_name);

    image_stem == requested_stem
}

impl PlatformProcess for WindowsProcess {
    fn attach_by_pid(pid: u32) -> Result<Self> {
        Ok(WindowsProcess {
            handle: open(pid)?,
            write_handle: Mutex::new(None),
            pid,
        })
    }

    fn attach_by_name(name: &str) -> Result<Self> {
        // EnumProcesses reports the number of bytes written, but does not
        // explicitly report truncation. Keep growing until the buffer has
        // unused capacity, as recommended by the PSAPI documentation.
        let pids = {
            let mut capacity = 1024usize;
            loop {
                let mut buffer = vec![0u32; capacity];
                let mut bytes_returned = 0u32;
                let ok = unsafe {
                    EnumProcesses(
                        buffer.as_mut_ptr(),
                        (buffer.len() * std::mem::size_of::<u32>()) as u32,
                        &mut bytes_returned,
                    )
                };
                if ok == 0 {
                    let error = unsafe { GetLastError() };
                    return Err(KernError::Platform(format!(
                        "EnumProcesses failed (Win32 error {error})"
                    )));
                }

                let count = bytes_returned as usize / std::mem::size_of::<u32>();
                if count < buffer.len() {
                    buffer.truncate(count);
                    break buffer;
                }

                capacity = capacity.checked_mul(2).ok_or_else(|| {
                    KernError::Platform("process list exceeded addressable capacity".into())
                })?;
            }
        };

        let mut opened = 0usize;
        let mut open_failures = 0usize;
        let mut image_query_failures = 0usize;
        let mut last_image_query_error = 0u32;
        let mut sample_image_paths = Vec::new();

        for &pid in &pids {
            if pid == 0 {
                continue;
            }

            let handle = match open(pid) {
                Ok(handle) => handle,
                Err(_) => {
                    open_failures += 1;
                    continue;
                }
            };
            opened += 1;

            let image_path = match process_image_path(handle) {
                Ok(path) => path,
                Err(error) => {
                    image_query_failures += 1;
                    last_image_query_error = error;
                    unsafe { CloseHandle(handle) };
                    continue;
                }
            };

            if sample_image_paths.len() < 6 {
                sample_image_paths.push(image_path.clone());
            }

            if executable_name_matches(&image_path, name) {
                return Ok(WindowsProcess {
                    handle,
                    write_handle: Mutex::new(None),
                    pid,
                });
            }

            unsafe { CloseHandle(handle) };
        }

        Err(KernError::ProcessNotFound(format!(
            "{name} (EnumProcesses returned {} PIDs; OpenProcess succeeded {opened} times and failed {open_failures} times; image-path queries failed {image_query_failures} times; last query error {last_image_query_error}; sample paths: [{}])",
            pids.len(),
            sample_image_paths.join(" | ")
        )))
    }

    fn pid(&self) -> u32 {
        self.pid
    }

    fn module_base(&self, module_name: &str) -> Result<Address> {
        // Microsoft documents EnumProcessModules -> GetModuleBaseName as the
        // standard way to identify a module in another process. The returned
        // HMODULE is then passed to GetModuleInformation for its load address.
        let mut capacity = 64usize;
        let modules = loop {
            let byte_capacity = capacity
                .checked_mul(std::mem::size_of::<HMODULE>())
                .and_then(|size| u32::try_from(size).ok())
                .ok_or_else(|| {
                    KernError::Platform("module list exceeded addressable capacity".into())
                })?;

            let mut modules = vec![0 as HMODULE; capacity];
            let mut bytes_needed = 0u32;
            let ok = unsafe {
                EnumProcessModules(
                    self.handle,
                    modules.as_mut_ptr(),
                    byte_capacity,
                    &mut bytes_needed,
                )
            };
            if ok == 0 {
                let error = unsafe { GetLastError() };
                return Err(KernError::Platform(format!(
                    "EnumProcessModules failed for pid {} (Win32 error {error})",
                    self.pid
                )));
            }

            let module_size = std::mem::size_of::<HMODULE>();
            if bytes_needed as usize % module_size != 0 {
                return Err(KernError::Platform(format!(
                    "EnumProcessModules returned an invalid byte count: {bytes_needed}"
                )));
            }

            let count = bytes_needed as usize / module_size;
            if count >= capacity {
                capacity = capacity.checked_mul(2).ok_or_else(|| {
                    KernError::Platform("module list exceeded addressable capacity".into())
                })?;
                continue;
            }

            modules.truncate(count);
            break modules;
        };

        let wanted = module_name
            .rsplit(|ch| ch == '\\' || ch == '/')
            .next()
            .unwrap_or(module_name);

        for module in modules {
            let mut name_buffer = [0u16; 32768];
            let name_length = unsafe {
                GetModuleBaseNameW(
                    self.handle,
                    module,
                    name_buffer.as_mut_ptr(),
                    name_buffer.len() as u32,
                )
            };
            if name_length == 0 {
                continue;
            }

            let found = OsString::from_wide(&name_buffer[..name_length as usize])
                .to_string_lossy()
                .into_owned();
            if !found.eq_ignore_ascii_case(wanted) {
                continue;
            }

            let mut information: MODULEINFO = unsafe { std::mem::zeroed() };
            let ok = unsafe {
                GetModuleInformation(
                    self.handle,
                    module,
                    &mut information,
                    std::mem::size_of::<MODULEINFO>() as u32,
                )
            };
            if ok == 0 {
                let error = unsafe { GetLastError() };
                return Err(KernError::Platform(format!(
                    "GetModuleInformation failed for module {found} in pid {} (Win32 error {error})",
                    self.pid
                )));
            }

            let base = information.lpBaseOfDll as usize as u64;
            if base == 0 {
                return Err(KernError::Platform(format!(
                    "GetModuleInformation returned a null base for module {found} in pid {}",
                    self.pid
                )));
            }
            return Ok(Address(base));
        }

        Err(KernError::Platform(format!(
            "module not found in target process: {module_name}"
        )))
    }

    fn read(&self, addr: Address, buf: &mut [u8]) -> Result<()> {
        let mut read_len: usize = 0;
        let ok = unsafe {
            ReadProcessMemory(
                self.handle,
                addr.0 as *const _,
                buf.as_mut_ptr() as *mut _,
                buf.len(),
                &mut read_len,
            )
        };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            return Err(KernError::Platform(format!(
                "ReadProcessMemory failed at {addr} (read {read_len}/{}, Win32 error {error})",
                buf.len()
            )));
        }
        if read_len != buf.len() {
            return Err(KernError::Platform(format!(
                "ReadProcessMemory returned a partial read at {addr} (read {read_len}/{})",
                buf.len()
            )));
        }
        Ok(())
    }

    fn write(&self, addr: Address, data: &[u8]) -> Result<()> {
        let mut slot = self
            .write_handle
            .lock()
            .map_err(|_| KernError::Platform("write-handle lock was poisoned".into()))?;
        if slot.is_none() {
            let access = PROCESS_QUERY_INFORMATION
                | PROCESS_VM_READ
                | PROCESS_VM_WRITE
                | PROCESS_VM_OPERATION;
            let handle = unsafe { OpenProcess(access, 0, self.pid) };
            if handle == 0 {
                let error = unsafe { GetLastError() };
                return Err(KernError::Platform(format!(
                    "OpenProcess could not obtain write access for pid {} (Win32 error {error})",
                    self.pid
                )));
            }
            *slot = Some(handle);
        }

        let handle = (*slot).expect("write handle initialized above");
        let mut written: usize = 0;
        let ok = unsafe {
            WriteProcessMemory(
                handle,
                addr.0 as *const _,
                data.as_ptr() as *const _,
                data.len(),
                &mut written,
            )
        };
        if ok == 0 {
            let error = unsafe { GetLastError() };
            return Err(KernError::Platform(format!(
                "WriteProcessMemory failed at {addr} (wrote {written}/{}, Win32 error {error})",
                data.len()
            )));
        }
        if written != data.len() {
            return Err(KernError::Platform(format!(
                "WriteProcessMemory returned a partial write at {addr} (wrote {written}/{})",
                data.len()
            )));
        }
        Ok(())
    }

    fn regions(&self) -> Result<Vec<MemoryRegion>> {
        let mut out = Vec::new();
        let mut addr: u64 = 0;

        loop {
            let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
            let returned = unsafe {
                VirtualQueryEx(
                    self.handle,
                    addr as *const _,
                    &mut info,
                    std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
                )
            };

            if returned == 0 {
                let error = unsafe { GetLastError() };
                // VirtualQueryEx reports ERROR_INVALID_PARAMETER when the
                // query address has advanced past the process address space.
                if error == ERROR_INVALID_PARAMETER {
                    break;
                }
                return Err(KernError::Platform(format!(
                    "VirtualQueryEx failed at 0x{addr:X} for pid {} (Win32 error {error})",
                    self.pid
                )));
            }

            if returned < std::mem::size_of::<MEMORY_BASIC_INFORMATION>() {
                return Err(KernError::Platform(format!(
                    "VirtualQueryEx returned a short MEMORY_BASIC_INFORMATION record at 0x{addr:X}"
                )));
            }

            let protect = info.Protect & 0xFF; // remove PAGE_GUARD/PAGE_NOCACHE modifiers
            let committed = info.State == 0x1000; // MEM_COMMIT
            let not_guarded = (info.Protect & 0x100) == 0; // PAGE_GUARD
            let readable = committed
                && not_guarded
                && matches!(
                    protect,
                    PAGE_READONLY
                        | PAGE_READWRITE
                        | PAGE_WRITECOPY
                        | PAGE_EXECUTE_READ
                        | PAGE_EXECUTE_READWRITE
                        | PAGE_EXECUTE_WRITECOPY
                );
            let writable = committed
                && not_guarded
                && matches!(
                    protect,
                    PAGE_READWRITE
                        | PAGE_WRITECOPY
                        | PAGE_EXECUTE_READWRITE
                        | PAGE_EXECUTE_WRITECOPY
                );
            let executable = committed
                && not_guarded
                && matches!(
                    protect,
                    PAGE_EXECUTE
                        | PAGE_EXECUTE_READ
                        | PAGE_EXECUTE_READWRITE
                        | PAGE_EXECUTE_WRITECOPY
                );

            // A null AllocationBase is common for free/reserved regions. Passing
            // it to GetModuleFileNameExW asks Windows for the process executable
            // path, which used to label unrelated regions as the main module and
            // falsely return address zero. Only image mappings with a real base
            // are considered modules.
            let is_image = info.Type == 0x0100_0000 /* MEM_IMAGE */
                && !info.AllocationBase.is_null();

            let name = if is_image {
                let mut name_buf = [0u16; 32768];
                let name_len = unsafe {
                    GetModuleFileNameExW(
                        self.handle,
                        info.AllocationBase as _,
                        name_buf.as_mut_ptr(),
                        name_buf.len() as u32,
                    )
                };
                if name_len > 0 {
                    Some(
                        OsString::from_wide(&name_buf[..name_len as usize])
                            .to_string_lossy()
                            .into_owned(),
                    )
                } else {
                    None
                }
            } else {
                None
            };

            out.push(MemoryRegion {
                base: Address(info.BaseAddress as u64),
                module_base: if is_image {
                    Some(Address(info.AllocationBase as u64))
                } else {
                    None
                },
                size: info.RegionSize,
                readable,
                writable,
                executable,
                name,
            });

            let next = (info.BaseAddress as u64).saturating_add(info.RegionSize as u64);
            if next <= addr {
                break;
            }
            addr = next;
        }

        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::executable_name_matches;

    #[test]
    fn matches_process_name_by_basename() {
        assert!(executable_name_matches(
            r"C:\windows\system32\notepad.exe",
            "notepad.exe"
        ));
        assert!(executable_name_matches(
            r"C:\windows\system32\notepad.exe",
            "notepad"
        ));
        assert!(executable_name_matches(
            r"C:\windows\system32\notepad.exe",
            r"C:\windows\system32\NOTEPAD.EXE"
        ));
        assert!(!executable_name_matches(
            r"C:\windows\system32\notepad.exe",
            "wordpad.exe"
        ));
    }
}
