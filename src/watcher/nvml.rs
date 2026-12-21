//! NVML is optional at runtime. Keep its handle and ABI-specific data on the worker thread.
use super::{Gpu, Process};
use libloading::Library;
use std::collections::BTreeMap;
use std::ffi::{c_char, c_int, c_uint, c_void, CStr};
use std::fs;
use std::mem::size_of;

type Device = *mut c_void;
type ResultCode = c_int;
type MemoryFn = unsafe extern "C" fn(Device, *mut Memory) -> ResultCode;
type ProcessesFn = unsafe extern "C" fn(Device, *mut c_uint, *mut ProcessInfo) -> ResultCode;
type ShutdownFn = unsafe extern "C" fn() -> ResultCode;
const MIB: u64 = 1024 * 1024;

#[repr(C)]
#[derive(Default)]
struct Memory {
    version: c_uint,
    total: u64,
    reserved: u64,
    free: u64,
    used: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessInfo {
    pid: c_uint,
    used: u64,
    gpu_instance: c_uint,
    compute_instance: c_uint,
}

pub(super) struct Nvml {
    _library: Library,
    device: Device,
    name: String,
    memory: MemoryFn,
    graphics: ProcessesFn,
    compute: ProcessesFn,
    shutdown: ShutdownFn,
}

impl Nvml {
    pub(super) fn open() -> Option<Self> {
        // SAFETY: resolve the exact versioned NVIDIA ABI before calling init. All
        // pointers stay inside this object until shutdown precedes library unload.
        unsafe {
            let library = Library::new("libnvidia-ml.so.1").ok()?;
            let init = *library.get::<ShutdownFn>(b"nvmlInit_v2").ok()?;
            let shutdown = *library.get::<ShutdownFn>(b"nvmlShutdown").ok()?;
            let handle = *library
                .get::<unsafe extern "C" fn(c_uint, *mut Device) -> ResultCode>(
                    b"nvmlDeviceGetHandleByIndex_v2",
                )
                .ok()?;
            let get_name = *library
                .get::<unsafe extern "C" fn(Device, *mut c_char, c_uint) -> ResultCode>(
                    b"nvmlDeviceGetName",
                )
                .ok()?;
            let memory = *library
                .get::<MemoryFn>(b"nvmlDeviceGetMemoryInfo_v2")
                .ok()?;
            let graphics = *library
                .get::<ProcessesFn>(b"nvmlDeviceGetGraphicsRunningProcesses_v3")
                .ok()?;
            let compute = *library
                .get::<ProcessesFn>(b"nvmlDeviceGetComputeRunningProcesses_v3")
                .ok()?;
            if init() != 0 {
                return None;
            }
            let mut device = std::ptr::null_mut();
            let mut name = [0 as c_char; 128];
            if handle(0, &mut device) != 0
                || get_name(device, name.as_mut_ptr(), name.len() as u32) != 0
            {
                shutdown();
                return None;
            }
            name[127] = 0;
            Some(Self {
                _library: library,
                device,
                name: CStr::from_ptr(name.as_ptr()).to_string_lossy().into_owned(),
                memory,
                graphics,
                compute,
                shutdown,
            })
        }
    }

    pub(super) fn sample(&self) -> Option<Gpu> {
        let mut data = Memory {
            version: (2 << 24) | size_of::<Memory>() as u32,
            ..Default::default()
        };
        // SAFETY: Memory matches nvmlMemory_v2_t and the device is live.
        if unsafe { (self.memory)(self.device, &mut data) } != 0 {
            return None;
        }
        Some(Gpu {
            name: self.name.clone(),
            total_mib: data.total / MIB,
            used_mib: data.used / MIB,
            free_mib: data.free / MIB,
            reserved_mib: data.reserved / MIB,
        })
    }

    pub(super) fn processes(&self) -> Vec<Process> {
        let mut by_pid = BTreeMap::new();
        for (fetch, kind) in [(self.graphics, "graphics"), (self.compute, "compute")] {
            let mut rows = vec![ProcessInfo::default(); 64];
            loop {
                let mut count = rows.len() as u32;
                // SAFETY: NVML receives the number of writable nvmlProcessInfo_t entries.
                let code = unsafe { fetch(self.device, &mut count, rows.as_mut_ptr()) };
                if code == 7 && (rows.len() as u32..4096).contains(&count) {
                    // NVML_ERROR_INSUFFICIENT_SIZE, allow headroom for newcomers.
                    rows.resize(count as usize + 8, ProcessInfo::default());
                    continue;
                }
                if code != 0 {
                    break;
                }
                for row in rows.iter().take(count as usize) {
                    if row.used == u64::MAX {
                        continue; // NVML_VALUE_NOT_AVAILABLE
                    }
                    let process = by_pid.entry(row.pid).or_insert_with(|| Process {
                        pid: row.pid,
                        name: fs::read_to_string(format!("/proc/{}/comm", row.pid))
                            .map(|s| s.trim_end().to_owned())
                            .unwrap_or_else(|_| format!("PID {}", row.pid)),
                        used_mib: 0,
                        kind: kind.into(),
                        status: "readonly",
                        executable_path: None,
                        may_close: false,
                        unit: None,
                    });
                    // A PID in both tables reports the same allocation twice.
                    process.used_mib = process.used_mib.max(row.used / MIB);
                    if process.kind != kind {
                        process.kind = "both".into();
                    }
                }
                break;
            }
        }
        let mut rows: Vec<_> = by_pid.into_values().collect();
        rows.sort_by_key(|row| std::cmp::Reverse(row.used_mib));
        rows
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: each successful open balances exactly one init.
        unsafe {
            (self.shutdown)();
        }
    }
}
