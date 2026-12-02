// Raw FFI to libbinder_ndk (the stable C API) and the parcel helpers the
// Performance HAL needs.
//
// The AIDL transport is implemented by hand instead of through generated C++
// code: the interface is fixed (vendor.oplus.hardware.performance.
// IPerformance, version 1, 169 methods numbered 1..169 plus the reserved pair
// getInterfaceVersion@0xffffff / getInterfaceHash@0xfffffe), so the wire format
// is fully known and the NDK C API is a stable C ABI Rust can bind directly.
//
// Wire format, matching what the generated ndk backend produces:
//   * incoming transactions arrive with the interface token already consumed,
//   * in-parameters are read in declaration order,
//   * every reply starts with a status header (int32 exception code, 0 = OK),
//   * after the header the out-parameter is written: an int32, a bool (an
//     int32), a string, a parcelable (its fields inline, no length prefix,
//     because AIDL writes a parcelable as a fixed sequence of its members),
//     or an array (int32 count + elements).
//
// Two things this HAL needs that the Orms port did not: reading and writing
// bool, and reading and writing a raw parcelable whose members span several
// primitive types. The parcelable field accesses go through the same AParcel
// functions the generated code calls.

#![allow(dead_code)]

use std::ffi::{c_char, c_void, CString};
use std::os::raw::c_int;
use std::ptr;

use perf_service::parcelables::{
    OsvelteVersionRet, ProcMemStat, ProcMemStatRet, ProcReqHal, ProcReqItemHal,
};
use perf_service::perf_v4::{TaskWakeInfo, ThreadInfo};

#[repr(C)]
pub struct AIBinder {
    _private: [u8; 0],
}
#[repr(C)]
pub struct AIBinder_Class {
    _private: [u8; 0],
}
#[repr(C)]
pub struct AParcel {
    _private: [u8; 0],
}
#[repr(C)]
pub struct AStatus {
    _private: [u8; 0],
}

pub type BinderStatus = c_int;
pub type TransactionCode = u32;

pub const STATUS_OK: BinderStatus = 0;

pub const TRANSACTION_GET_INTERFACE_VERSION: TransactionCode = 16777215;
pub const TRANSACTION_GET_INTERFACE_HASH: TransactionCode = 16777214;

pub const LOG_LEVEL_INFO: c_int = 4;
pub const LOG_LEVEL_ERROR: c_int = 6;

pub type OnCreate = unsafe extern "C" fn(args: *mut c_void) -> *mut c_void;
pub type OnDestroy = unsafe extern "C" fn(user_data: *mut c_void);
pub type OnTransact = unsafe extern "C" fn(
    binder: *mut AIBinder,
    code: TransactionCode,
    in_parcel: *const AParcel,
    out_parcel: *mut AParcel,
) -> BinderStatus;

extern "C" {
    // android/binder_ibinder.h
    pub fn AIBinder_Class_define(
        interface_descriptor: *const c_char,
        on_create: OnCreate,
        on_destroy: OnDestroy,
        on_transact: OnTransact,
    ) -> *mut AIBinder_Class;
    pub fn AIBinder_new(class: *mut AIBinder_Class, args: *mut c_void) -> *mut AIBinder;
    pub fn AIBinder_getUserData(binder: *mut AIBinder) -> *mut c_void;
    // android/binder_stability.h (mandatory for @VintfStability vendor HALs)
    pub fn AIBinder_markVintfStability(binder: *mut AIBinder);

    // android/binder_manager.h (platform header)
    pub fn AServiceManager_addService(
        binder: *mut AIBinder,
        instance: *const c_char,
    ) -> BinderStatus;

    // android/binder_process.h (platform header)
    pub fn ABinderProcess_setThreadPoolMaxThreadCount(num_threads: u32) -> bool;
    pub fn ABinderProcess_startThreadPool();
    pub fn ABinderProcess_joinThreadPool();

    // android/binder_parcel.h
    pub fn AParcel_writeInt32(parcel: *mut AParcel, value: i32) -> BinderStatus;
    pub fn AParcel_readInt32(parcel: *const AParcel, value: *mut i32) -> BinderStatus;
    pub fn AParcel_writeInt64(parcel: *mut AParcel, value: i64) -> BinderStatus;
    pub fn AParcel_readInt64(parcel: *const AParcel, value: *mut i64) -> BinderStatus;
    pub fn AParcel_writeBool(parcel: *mut AParcel, value: bool) -> BinderStatus;
    pub fn AParcel_readBool(parcel: *const AParcel, value: *mut bool) -> BinderStatus;
    pub fn AParcel_writeByte(parcel: *mut AParcel, value: i8) -> BinderStatus;
    pub fn AParcel_readByte(parcel: *const AParcel, value: *mut i8) -> BinderStatus;
    pub fn AParcel_writeString(
        parcel: *mut AParcel,
        string: *const c_char,
        length: i32,
    ) -> BinderStatus;
    pub fn AParcel_readString(
        parcel: *const AParcel,
        string_data: *mut c_void,
        allocator: Option<unsafe extern "C" fn(*mut c_void, i32, *mut *mut c_char) -> bool>,
    ) -> BinderStatus;
    pub fn AParcel_writeInt32Array(
        parcel: *mut AParcel,
        array: *const i32,
        length: i32,
    ) -> BinderStatus;
    pub fn AParcel_readInt32Array(
        parcel: *const AParcel,
        array_data: *mut c_void,
        allocator: Option<unsafe extern "C" fn(*mut c_void, i32, *mut *mut i32) -> bool>,
    ) -> BinderStatus;
    pub fn AParcel_writeStatusHeader(parcel: *mut AParcel, status: *const AStatus) -> BinderStatus;
    pub fn AParcel_getDataPosition(parcel: *const AParcel) -> i32;
    pub fn AParcel_setDataPosition(parcel: *mut AParcel, position: i32) -> BinderStatus;

    // android/binder_status.h
    pub fn AStatus_newOk() -> *mut AStatus;
    pub fn AStatus_delete(status: *mut AStatus);

    // android/log.h
    pub fn __android_log_print(prio: c_int, tag: *const c_char, fmt: *const c_char, ...) -> c_int;
    // sys/system_properties.h
    fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
}

/// Centralized verbose-logging gate. The vendor property is an alias and
/// takes precedence; "1"/"true" enables, an unset/"0"/"false" value disables.
pub fn debug_enabled() -> bool {
    const PROP_VALUE_MAX: usize = 92;

    fn read(key: &str) -> Option<String> {
        let key = CString::new(key).ok()?;
        let mut buf = vec![0u8; PROP_VALUE_MAX];
        let n = unsafe { __system_property_get(key.as_ptr(), buf.as_mut_ptr() as *mut c_char) };
        if n <= 0 {
            return None;
        }
        buf.truncate(n as usize);
        String::from_utf8(buf).ok()
    }

    if let Some(value) = read("persist.vendor.rianixia.debug") {
        return value == "1" || value == "true";
    }
    read("persist.sys.rianixia.debug")
        .map(|value| value == "1" || value == "true")
        .unwrap_or(false)
}

pub fn log(level: c_int, tag: &str, msg: &str) {
    // INFO and below is verbose output; WARN/ERROR report real failures.
    if level <= LOG_LEVEL_INFO && !debug_enabled() {
        return;
    }
    let tag = match CString::new(tag) {
        Ok(t) => t,
        Err(_) => return,
    };
    let fmt = CString::new("%s").unwrap();
    let msg = match CString::new(msg) {
        Ok(m) => m,
        Err(_) => return,
    };
    // SAFETY: all three strings are valid NUL-terminated C strings.
    unsafe {
        __android_log_print(level, tag.as_ptr(), fmt.as_ptr(), msg.as_ptr());
    }
}

// --- write side ------------------------------------------------------------

pub fn write_ok_status(out: *mut AParcel) -> Result<(), BinderStatus> {
    // SAFETY: out is a valid reply parcel from onTransact.
    let status = unsafe { AStatus_newOk() };
    if status.is_null() {
        return Err(-1);
    }
    let rc = unsafe { AParcel_writeStatusHeader(out, status) };
    unsafe { AStatus_delete(status) };
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(rc)
    }
}

pub fn write_i32(out: *mut AParcel, value: i32) -> Result<(), BinderStatus> {
    // SAFETY: out is a valid reply parcel.
    let rc = unsafe { AParcel_writeInt32(out, value) };
    ok_or(rc)
}

pub fn write_i64(out: *mut AParcel, value: i64) -> Result<(), BinderStatus> {
    // SAFETY: out is a valid reply parcel.
    let rc = unsafe { AParcel_writeInt64(out, value) };
    ok_or(rc)
}

pub fn read_i64(in_parcel: *const AParcel) -> Result<i64, BinderStatus> {
    let mut value: i64 = 0;
    // SAFETY: in_parcel is a valid incoming data parcel.
    let rc = unsafe { AParcel_readInt64(in_parcel, &mut value) };
    ok_or(rc).map(|()| value)
}

pub fn write_bool(out: *mut AParcel, value: bool) -> Result<(), BinderStatus> {
    // SAFETY: out is a valid reply parcel.
    let rc = unsafe { AParcel_writeBool(out, value) };
    ok_or(rc)
}

pub fn write_byte(out: *mut AParcel, value: i8) -> Result<(), BinderStatus> {
    // SAFETY: out is a valid reply parcel.
    let rc = unsafe { AParcel_writeByte(out, value) };
    ok_or(rc)
}

pub fn write_string(out: *mut AParcel, value: &str) -> Result<(), BinderStatus> {
    let cstr = match CString::new(value) {
        Ok(c) => c,
        // A NUL inside the payload cannot be written to a parcel as a C
        // string. STATUS_BAD_VALUE, rather than silently truncating.
        Err(_) => return Err(-22),
    };
    // SAFETY: out is a valid reply parcel; cstr is NUL-terminated and its
    // length is passed explicitly as the UTF-8 byte count.
    let rc = unsafe { AParcel_writeString(out, cstr.as_ptr(), cstr.as_bytes().len() as i32) };
    ok_or(rc)
}

// --- read side -------------------------------------------------------------

pub fn read_i32(in_parcel: *const AParcel) -> Result<i32, BinderStatus> {
    let mut value: i32 = 0;
    // SAFETY: in_parcel is a valid incoming data parcel; &mut value is a
    // writable i32.
    let rc = unsafe { AParcel_readInt32(in_parcel, &mut value) };
    ok_or(rc).map(|()| value)
}

pub fn read_bool(in_parcel: *const AParcel) -> Result<bool, BinderStatus> {
    let mut value: bool = false;
    // SAFETY: as above, with a bool.
    let rc = unsafe { AParcel_readBool(in_parcel, &mut value) };
    ok_or(rc).map(|()| value)
}

pub fn read_byte(in_parcel: *const AParcel) -> Result<i8, BinderStatus> {
    let mut value: i8 = 0;
    // SAFETY: as above, with an i8.
    let rc = unsafe { AParcel_readByte(in_parcel, &mut value) };
    ok_or(rc).map(|()| value)
}

pub fn read_string(in_parcel: *const AParcel) -> Result<String, BinderStatus> {
    let mut ctx = StringCtx {
        buf: ptr::null_mut(),
        layout: std::alloc::Layout::new::<u8>(),
    };
    // SAFETY: in_parcel is a valid incoming data parcel. The allocator
    // callback leases a buffer that libbinder fills with the string, and the
    // StringCtx Drop frees it when the ctx goes out of scope.
    let rc = unsafe {
        AParcel_readString(
            in_parcel,
            &mut ctx as *mut StringCtx as *mut c_void,
            Some(string_allocator),
        )
    };
    if rc != STATUS_OK {
        return Err(rc);
    }
    if ctx.buf.is_null() {
        // A null string in the parcel reads as empty.
        return Ok(String::new());
    }
    // SAFETY: buf holds layout.size() bytes with the string and its NUL
    // terminator written by libbinder inside them.
    let bytes = unsafe { std::slice::from_raw_parts(ctx.buf, ctx.layout.size()) };
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    Ok(String::from_utf8_lossy(&bytes[..end]).into_owned())
}

pub fn read_i32_array(in_parcel: *const AParcel) -> Result<Vec<i32>, BinderStatus> {
    let mut ctx = Int32ArrayCtx {
        buf: ptr::null_mut(),
        layout: std::alloc::Layout::new::<i32>(),
    };
    // SAFETY: as with read_string, with i32 elements.
    let rc = unsafe {
        AParcel_readInt32Array(
            in_parcel,
            &mut ctx as *mut Int32ArrayCtx as *mut c_void,
            Some(i32_array_allocator),
        )
    };
    if rc != STATUS_OK {
        return Err(rc);
    }
    if ctx.buf.is_null() {
        // A null or empty array in the parcel reads as empty.
        return Ok(Vec::new());
    }
    // SAFETY: buf holds layout.size() bytes of i32s written by libbinder.
    let values = unsafe { std::slice::from_raw_parts(ctx.buf, ctx.layout.size() / 4) };
    Ok(values.to_vec())
}

// --- parcelable replies ----------------------------------------------------
//
// AIDL writes a parcelable inline, with no enclosing length: the generated
// `writeToParcel` of the struct is called straight into the reply parcel. So
// the field order below IS the wire format, and it is the same order the
// parcelables.rs serialisers use — which is what the host round-trip tests pin.
//
// The nested stats arrays are the one part that cannot be written through the
// per-field API: an array of parcelables is int32 count + each element inline,
// which AParcel has no single call for. Rather than hand-rolling length
// tracking, the array is serialised by the same Rust code the host tests
// exercise into a byte buffer, and that buffer is replayed field by field.
// The count and each element's fields are still written with the real AParcel
// calls, so the byte layout is produced by libbinder, not guessed.

pub fn write_parcelable(
    out: *mut AParcel,
    fields: impl FnOnce(*mut AParcel) -> Result<(), BinderStatus>,
) -> Result<(), BinderStatus> {
    // AIDL writes a parcelable as a non-null marker, then the body size in
    // bytes (counting the size field itself), then the fields. The client reads
    // the size first and rejects a body that does not declare it --
    // BadParcelableException, which crashes a system_server caller.
    write_i32(out, 1)?;
    let size_at = unsafe { AParcel_getDataPosition(out) };
    write_i32(out, 0)?;
    fields(out)?;
    let size = unsafe { AParcel_getDataPosition(out) } - size_at;
    ok_or(unsafe { AParcel_setDataPosition(out, size_at) })?;
    write_i32(out, size)?;
    ok_or(unsafe { AParcel_setDataPosition(out, size_at + size) })
}

pub fn write_proc_req_item_hal(out: *mut AParcel, item: &ProcReqItemHal) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_string(out, &item.key)?;
        write_string(out, &item.label)?;
        write_i32(out, item.upload_type)
    })
}

pub fn write_proc_mem_stat(out: *mut AParcel, stat: &ProcMemStat) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_string(out, &stat.comm)?;
        write_bool(out, stat.is_32bit)?;
        write_i32(out, stat.oom_score_adj as i32)?;
        write_i32(out, stat.nr_fds)?;
        write_i32(out, stat.uid)?;
        write_i32(out, stat.pid)?;
        write_i32(out, stat.ppid)?;
        write_i32(out, stat.anon)?;
        write_i32(out, stat.file)?;
        write_i32(out, stat.shmem)?;
        write_i32(out, stat.swap)?;
        write_i32(out, stat.vss)?;
        write_i32(out, stat.pss)?;
        write_i32(out, stat.swap_rss)?;
        write_i32(out, stat.javaheap)?;
        write_i32(out, stat.nativeheap)?;
        write_i32(out, stat.ashmem)?;
        write_i32(out, stat.dmabuf)?;
        write_i32(out, stat.gpu)
    })
}

pub fn write_proc_req_hal(out: *mut AParcel, value: &ProcReqHal) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_string(out, &value.proc)?;
        write_i32(out, value.items.len() as i32)?;
        for item in &value.items {
            write_proc_req_item_hal(out, item)?;
        }
        Ok(())
    })
}

pub fn write_proc_mem_stat_ret(out: *mut AParcel, value: &ProcMemStatRet) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_i32(out, value.status)?;
        write_i32(out, value.arr_ms.len() as i32)?;
        for stat in &value.arr_ms {
            write_proc_mem_stat(out, stat)?;
        }
        Ok(())
    })
}

pub fn write_osvelte(out: *mut AParcel, value: &OsvelteVersionRet) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_i32(out, value.status)?;
        write_i32(out, value.major)?;
        write_i32(out, value.minor)
    })
}

/// ThreadInfo: the seven ints in the framework's writeToParcel order.
pub fn write_thread_info(out: *mut AParcel, value: &ThreadInfo) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_i32(out, value.pid)?;
        write_i32(out, value.tid)?;
        write_i32(out, value.source_pid)?;
        write_i32(out, value.utils)?;
        write_i32(out, value.nice)?;
        write_i32(out, value.wake_cnt)?;
        write_i32(out, value.total_wake_cnt)
    })
}

/// TaskWakeInfo: ret, then a typed array of ThreadInfo (count + elements).
pub fn write_task_wake_info(out: *mut AParcel, value: &TaskWakeInfo) -> Result<(), BinderStatus> {
    write_parcelable(out, |out| {
        write_i32(out, value.ret)?;
        write_i32(out, value.list.len() as i32)?;
        for item in &value.list {
            write_thread_info(out, item)?;
        }
        Ok(())
    })
}

fn ok_or(rc: BinderStatus) -> Result<(), BinderStatus> {
    if rc == STATUS_OK {
        Ok(())
    } else {
        Err(rc)
    }
}

/// A binder transaction is capped at 1 MiB, so no larger string is legitimate.
const MAX_PARCEL_STRING: usize = 1 << 20;

struct StringCtx {
    buf: *mut u8,
    layout: std::alloc::Layout,
}

impl Drop for StringCtx {
    fn drop(&mut self) {
        if !self.buf.is_null() {
            // SAFETY: buf was allocated with exactly this layout.
            unsafe { std::alloc::dealloc(self.buf, self.layout) };
        }
    }
}

unsafe extern "C" fn string_allocator(
    data: *mut c_void,
    length: i32,
    buffer: *mut *mut c_char,
) -> bool {
    let ctx = &mut *(data as *mut StringCtx);
    // AParcel_stringAllocator contract (binder_parcel.h): length includes the
    // NUL terminator, and -1 means a null string, which succeeds with no
    // buffer. 0 is documented as never sent; treat it the same way.
    if length <= 0 {
        return true;
    }
    if (length as usize) > MAX_PARCEL_STRING {
        return false;
    }
    let layout = match std::alloc::Layout::from_size_align(length as usize, 1) {
        Ok(l) => l,
        Err(_) => return false,
    };
    let p = std::alloc::alloc(layout);
    if p.is_null() {
        return false;
    }
    ctx.buf = p;
    ctx.layout = layout;
    *buffer = p as *mut c_char;
    true
}

const MAX_PARCEL_INT32_ARRAY: usize = 1 << 18; // 1 MiB of i32 elements

struct Int32ArrayCtx {
    buf: *mut i32,
    layout: std::alloc::Layout,
}

impl Drop for Int32ArrayCtx {
    fn drop(&mut self) {
        if !self.buf.is_null() {
            // SAFETY: buf was allocated with exactly this layout.
            unsafe { std::alloc::dealloc(self.buf as *mut u8, self.layout) };
        }
    }
}

unsafe extern "C" fn i32_array_allocator(
    data: *mut c_void,
    length: i32,
    buffer: *mut *mut i32,
) -> bool {
    let ctx = &mut *(data as *mut Int32ArrayCtx);
    // AParcel_int32ArrayAllocator: -1 means a null array, no buffer needed.
    if length <= 0 {
        return true;
    }
    if (length as usize) > MAX_PARCEL_INT32_ARRAY {
        return false;
    }
    let layout = match std::alloc::Layout::array::<i32>(length as usize) {
        Ok(l) => l,
        Err(_) => return false,
    };
    let p = std::alloc::alloc(layout) as *mut i32;
    if p.is_null() {
        return false;
    }
    ctx.buf = p;
    ctx.layout = layout;
    *buffer = p;
    true
}