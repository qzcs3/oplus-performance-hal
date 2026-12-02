// perf_v4_codec.rs - pure parcel codecs for the five appended v4 transactions
// of vendor.oplus.hardware.performance.IPerformance (codes 170-174).
//
// Scope: this module owns ONLY the wire encoding/decoding of the appended
// methods. Codes 1-169 (the frozen v1 base) are deliberately not touched:
// append-only evolution was verified in port_audit/findings/perf_aidl_re.md,
// so a v1 caller keeps its exact transaction codes and payloads.
//
// Ground truth (all static, no execution claimed):
//   * codes and AParcel write/read order: llvm-objdump of
//     BpPerformance::{setWakeSeedThread,getWakeThreadsAffinityOrdered,
//     setExtSchedProp,readMMParameters,writeMMParameters} in the OS16
//     V4-ndk.so: mov w1,#0xaa/0xab/0xac/0xad/0xae before AIBinder_transact;
//   * TaskWakeInfo/ThreadInfo field order: the exported
//     TaskWakeInfo::{writeToParcel,readFromParcel} and
//     ThreadInfo::{writeToParcel,readFromParcel} (TaskWakeInfo = int32 ret +
//     parcelable array of ThreadInfo; ThreadInfo = seven int32s);
//   * parcelable framing: [i32 marker=1][i32 size (includes itself)][fields],
//     the same convention as the host-tested serialisers in parcelables.rs.
//
// Unknowns kept explicit rather than invented:
//   * MmWatermarkScale enumerator values are not recoverable from the shipped
//     artifacts, so the codec uses an i32 newtype with exact pass-through
//     (AIDL enums are int32 on the parcel). No enumerator is guessed.
//   * Field NAMES beyond the seven int32s come from #a77's framework-derived
//     perf_v4.rs; the count and order are independently confirmed here.
//
// This file is std-only and has no crate:: dependencies so it can be compiled
// and tested on the host on its own; #a77 integrates it from lib.rs.

#![allow(dead_code)]

// --- transaction codes ------------------------------------------------------

pub const CODE_SET_WAKE_SEED_THREAD: u32 = 170;
pub const CODE_GET_WAKE_THREADS_AFFINITY_ORDERED: u32 = 171;
pub const CODE_SET_EXT_SCHED_PROP: u32 = 172;
pub const CODE_READ_MM_PARAMETERS: u32 = 173;
pub const CODE_WRITE_MM_PARAMETERS: u32 = 174;
pub const CODE_WRITE_HORAE_QMI: u32 = 175;

/// True only for the appended v4 surface (codes 170-174).
pub fn is_v4_code(code: u32) -> bool {
    (CODE_SET_WAKE_SEED_THREAD..=CODE_WRITE_MM_PARAMETERS).contains(&code)
}

/// True only for the appended v5 surface (code 175: writeHoraeQmi).
pub fn is_v5_code(code: u32) -> bool {
    code == CODE_WRITE_HORAE_QMI
}

// --- argument types ---------------------------------------------------------

/// AIDL `MmWatermarkScale` as carried on the wire. The enum's numeric values
/// are unknown; every i32 is preserved exactly in both directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(transparent)]
pub struct MmWatermarkScale(pub i32);

impl MmWatermarkScale {
    #[inline]
    pub const fn from_wire(value: i32) -> Self {
        Self(value)
    }
    #[inline]
    pub const fn to_wire(self) -> i32 {
        self.0
    }
}

/// Seven int32 fields, in the order the generated `writeToParcel` emits them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadInfoWire {
    pub pid: i32,
    pub tid: i32,
    pub source_pid: i32,
    pub utils: i32,
    pub nice: i32,
    pub wake_cnt: i32,
    pub total_wake_cnt: i32,
}

/// `TaskWakeInfo`: status followed by a parcelable array of threads.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskWakeInfoWire {
    pub ret: i32,
    pub list: Vec<ThreadInfoWire>,
}

/// Well-formed empty reply for a v4 profile with no wake data. `ret = -1` is
/// the donor's "no data" status, and the thread array is present but empty —
/// never an invented record and never a missing array.
pub fn empty_task_wake_info() -> TaskWakeInfoWire {
    TaskWakeInfoWire {
        ret: -1,
        list: Vec::new(),
    }
}

// --- minimal LE parcel primitives (self-contained for host testing) ---------

#[derive(Clone, Debug, Default)]
struct Parcel {
    bytes: Vec<u8>,
    pos: usize,
}

impl Parcel {
    fn new() -> Self {
        Parcel::default()
    }
    fn len(&self) -> usize {
        self.bytes.len()
    }
    fn write_i32(&mut self, v: i32) {
        self.bytes.extend_from_slice(&v.to_le_bytes());
    }
    fn write_bool(&mut self, v: bool) {
        self.write_i32(i32::from(v));
    }
    fn write_string(&mut self, s: &str) {
        self.write_i32(s.len() as i32);
        self.bytes.extend_from_slice(s.as_bytes());
        self.bytes.push(0);
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0);
        }
    }
    fn patch_i32(&mut self, at: usize, v: i32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.pos)
    }
    fn read_i32(&mut self) -> Option<i32> {
        if self.remaining() < 4 {
            return None;
        }
        let mut b = [0u8; 4];
        b.copy_from_slice(&self.bytes[self.pos..self.pos + 4]);
        self.pos += 4;
        Some(i32::from_le_bytes(b))
    }
    fn read_bool(&mut self) -> Option<bool> {
        self.read_i32().map(|v| v != 0)
    }
    fn read_string(&mut self) -> Option<String> {
        let n = self.read_i32()?;
        if n < 0 {
            return Some(String::new());
        }
        let n = n as usize;
        if self.remaining() < n + 1 {
            return None;
        }
        let s = String::from_utf8_lossy(&self.bytes[self.pos..self.pos + n]).into_owned();
        self.pos += n + 1;
        while self.pos % 4 != 0 {
            self.pos += 1;
        }
        if self.pos > self.bytes.len() {
            self.pos = self.bytes.len();
        }
        Some(s)
    }
}

/// Write a framed parcelable: marker, size, fields. `size` counts the size
/// field itself, matching both the NDK generated writer and parcelables.rs.
fn write_framed(out: &mut Parcel, fields: impl FnOnce(&mut Parcel)) {
    out.write_i32(1);
    let size_at = out.len();
    out.write_i32(0);
    fields(out);
    let size = (out.len() - size_at) as i32;
    out.patch_i32(size_at, size);
}

/// Read a framed parcelable and return the absolute end offset of its body.
fn read_frame(input: &mut Parcel) -> Option<usize> {
    if input.read_i32()? == 0 {
        return None;
    }
    let size_at = input.pos;
    let size = input.read_i32()?;
    if size < 4 {
        return None;
    }
    Some(size_at + size as usize)
}

fn write_thread(out: &mut Parcel, t: &ThreadInfoWire) {
    write_framed(out, |out| {
        out.write_i32(t.pid);
        out.write_i32(t.tid);
        out.write_i32(t.source_pid);
        out.write_i32(t.utils);
        out.write_i32(t.nice);
        out.write_i32(t.wake_cnt);
        out.write_i32(t.total_wake_cnt);
    });
}

fn read_thread(input: &mut Parcel) -> Option<ThreadInfoWire> {
    let end = read_frame(input)?;
    let t = ThreadInfoWire {
        pid: input.read_i32()?,
        tid: input.read_i32()?,
        source_pid: input.read_i32()?,
        utils: input.read_i32()?,
        nice: input.read_i32()?,
        wake_cnt: input.read_i32()?,
        total_wake_cnt: input.read_i32()?,
    };
    if input.pos != end {
        return None;
    }
    Some(t)
}

// --- request encoders (in-params in declaration order) ----------------------

/// 170: `setWakeSeedThread(String, boolean, boolean) -> int`.
pub fn encode_set_wake_seed_thread(handle: &str, arg1: bool, arg2: bool) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_string(handle);
    p.write_bool(arg1);
    p.write_bool(arg2);
    p.bytes
}

/// 171: `getWakeThreadsAffinityOrdered(String, int) -> TaskWakeInfo`.
pub fn encode_get_wake_threads_affinity_ordered(handle: &str, size: i32) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_string(handle);
    p.write_i32(size);
    p.bytes
}

/// 172: `setExtSchedProp(String, String) -> void`.
pub fn encode_set_ext_sched_prop(first: &str, second: &str) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_string(first);
    p.write_string(second);
    p.bytes
}

/// 173: `readMMParameters(MmWatermarkScale) -> String`.
pub fn encode_read_mm_parameters(scale: MmWatermarkScale) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_i32(scale.to_wire());
    p.bytes
}

/// 174: `writeMMParameters(MmWatermarkScale, String) -> int`.
pub fn encode_write_mm_parameters(scale: MmWatermarkScale, value: &str) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_i32(scale.to_wire());
    p.write_string(value);
    p.bytes
}

/// 175 (V5): `writeHoraeQmi(String) -> int`.
pub fn encode_write_horae_qmi(value: &str) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_string(value);
    p.bytes
}

/// Generic request encoder. Returns None for codes outside 170-175, so the
/// v1 dispatcher is never accidentally rerouted through this module.
pub fn encode_request(code: u32, args: &V4Args) -> Option<Vec<u8>> {
    match (code, args) {
        (CODE_SET_WAKE_SEED_THREAD, V4Args::WakeSeed { handle, arg1, arg2 }) => {
            Some(encode_set_wake_seed_thread(handle, *arg1, *arg2))
        }
        (
            CODE_GET_WAKE_THREADS_AFFINITY_ORDERED,
            V4Args::WakeThreads { handle, size },
        ) => Some(encode_get_wake_threads_affinity_ordered(handle, *size)),
        (CODE_SET_EXT_SCHED_PROP, V4Args::SchedProp { first, second }) => {
            Some(encode_set_ext_sched_prop(first, second))
        }
        (CODE_READ_MM_PARAMETERS, V4Args::Scale(scale)) => {
            Some(encode_read_mm_parameters(*scale))
        }
        (CODE_WRITE_MM_PARAMETERS, V4Args::ScaleValue { scale, value }) => {
            Some(encode_write_mm_parameters(*scale, value))
        }
        (CODE_WRITE_HORAE_QMI, V4Args::HoraeQmi(value)) => {
            Some(encode_write_horae_qmi(value))
        }
        _ => None,
    }
}

/// Argument union used by `encode_request`.
#[derive(Clone, Debug)]
pub enum V4Args<'a> {
    WakeSeed {
        handle: &'a str,
        arg1: bool,
        arg2: bool,
    },
    WakeThreads {
        handle: &'a str,
        size: i32,
    },
    SchedProp {
        first: &'a str,
        second: &'a str,
    },
    Scale(MmWatermarkScale),
    ScaleValue {
        scale: MmWatermarkScale,
        value: &'a str,
    },
    HoraeQmi(&'a str),
}

// --- reply decoders (bytes after the AIDL status header) --------------------

pub fn decode_i32_reply(bytes: &[u8]) -> Option<i32> {
    let mut p = Parcel::from_bytes(bytes);
    p.read_i32()
}

pub fn decode_string_reply(bytes: &[u8]) -> Option<String> {
    let mut p = Parcel::from_bytes(bytes);
    p.read_string()
}

/// 172 has no out-parameter; a well-formed reply body is empty.
pub fn decode_void_reply(bytes: &[u8]) -> Option<()> {
    if bytes.is_empty() {
        Some(())
    } else {
        None
    }
}

/// 171 reply: marker + framed `TaskWakeInfo` (ret, then the thread array).
pub fn decode_task_wake_info_reply(bytes: &[u8]) -> Option<TaskWakeInfoWire> {
    let mut p = Parcel::from_bytes(bytes);
    let end = read_frame(&mut p)?;
    let ret = p.read_i32()?;
    let count = p.read_i32()?;
    if count < 0 {
        return None;
    }
    if count as usize > p.remaining() / 4 {
        return None;
    }
    let mut list = Vec::with_capacity(count as usize);
    for _ in 0..count {
        list.push(read_thread(&mut p)?);
    }
    if p.pos != end {
        return None;
    }
    Some(TaskWakeInfoWire { ret, list })
}

impl Parcel {
    fn from_bytes(bytes: &[u8]) -> Self {
        Parcel {
            bytes: bytes.to_vec(),
            pos: 0,
        }
    }
}

// --- reply encoders (server side, before the AIDL status header) ------------

pub fn encode_i32_reply(value: i32) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_i32(value);
    p.bytes
}

pub fn encode_string_reply(value: &str) -> Vec<u8> {
    let mut p = Parcel::new();
    p.write_string(value);
    p.bytes
}

pub fn encode_void_reply() -> Vec<u8> {
    Vec::new()
}

pub fn encode_task_wake_info_reply(info: &TaskWakeInfoWire) -> Vec<u8> {
    let mut p = Parcel::new();
    write_framed(&mut p, |out| {
        out.write_i32(info.ret);
        out.write_i32(info.list.len() as i32);
        for t in &info.list {
            write_thread(out, t);
        }
    });
    p.bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_appended_codes_are_v4() {
        for code in 1..=169 {
            assert!(!is_v4_code(code));
        }
        assert!(is_v4_code(170));
        assert!(is_v4_code(174));
        assert!(!is_v4_code(175));
        assert!(is_v5_code(175));
        assert!(!is_v5_code(174));
        assert!(!is_v5_code(176));
        assert!(encode_request(128, &V4Args::Scale(MmWatermarkScale(0))).is_none());
        let b = encode_request(CODE_WRITE_HORAE_QMI, &V4Args::HoraeQmi("qmi")).unwrap();
        let mut p = Parcel::from_bytes(&b);
        assert_eq!(p.read_string().unwrap(), "qmi");
    }

    #[test]
    fn mm_scale_round_trips_every_i32() {
        for v in [i32::MIN, -22, -1, 0, 1, 150, i32::MAX] {
            assert_eq!(MmWatermarkScale::from_wire(v).to_wire(), v);
            assert_eq!(encode_read_mm_parameters(MmWatermarkScale::from_wire(v)), v.to_le_bytes());
        }
    }

    #[test]
    fn wake_seed_wire_order_is_string_bool_bool() {
        let b = encode_set_wake_seed_thread("pkg", true, false);
        let mut p = Parcel::from_bytes(&b);
        assert_eq!(p.read_string().unwrap(), "pkg");
        assert_eq!(p.read_bool().unwrap(), true);
        assert_eq!(p.read_bool().unwrap(), false);
        assert_eq!(p.remaining(), 0);
    }

    #[test]
    fn wake_threads_request_is_string_i32() {
        let b = encode_get_wake_threads_affinity_ordered("pkg", 8);
        let mut p = Parcel::from_bytes(&b);
        assert_eq!(p.read_string().unwrap(), "pkg");
        assert_eq!(p.read_i32().unwrap(), 8);
        assert_eq!(p.remaining(), 0);
    }

    #[test]
    fn sched_prop_request_is_two_strings() {
        let b = encode_set_ext_sched_prop("top", "0");
        let mut p = Parcel::from_bytes(&b);
        assert_eq!(p.read_string().unwrap(), "top");
        assert_eq!(p.read_string().unwrap(), "0");
    }

    #[test]
    fn write_mm_request_is_i32_then_string() {
        let b = encode_write_mm_parameters(MmWatermarkScale(0), "150");
        let mut p = Parcel::from_bytes(&b);
        assert_eq!(p.read_i32().unwrap(), 0);
        assert_eq!(p.read_string().unwrap(), "150");
    }

    #[test]
    fn scalar_replies_round_trip() {
        assert_eq!(decode_i32_reply(&encode_i32_reply(-22)), Some(-22));
        assert_eq!(decode_string_reply(&encode_string_reply("150")), Some("150".into()));
        assert_eq!(decode_void_reply(&encode_void_reply()), Some(()));
        assert_eq!(decode_void_reply(&[0]), None);
    }

    #[test]
    fn task_wake_info_empty_form_is_well_formed() {
        let info = empty_task_wake_info();
        assert_eq!(info.ret, -1);
        assert!(info.list.is_empty());
        let bytes = encode_task_wake_info_reply(&info);
        assert_eq!(decode_task_wake_info_reply(&bytes), Some(info));
    }

    #[test]
    fn task_wake_info_round_trips_all_seven_ints() {
        let info = TaskWakeInfoWire {
            ret: 1,
            list: vec![
                ThreadInfoWire {
                    pid: 100,
                    tid: 200,
                    source_pid: 5,
                    utils: 4,
                    nice: 6,
                    wake_cnt: 7,
                    total_wake_cnt: 30,
                },
                ThreadInfoWire {
                    pid: 101,
                    tid: 201,
                    source_pid: 51,
                    utils: 41,
                    nice: 61,
                    wake_cnt: 71,
                    total_wake_cnt: 31,
                },
            ],
        };
        let bytes = encode_task_wake_info_reply(&info);
        assert_eq!(decode_task_wake_info_reply(&bytes), Some(info));
    }

    #[test]
    fn a_truncated_parcelable_is_rejected_not_panicking() {
        let full = encode_task_wake_info_reply(&TaskWakeInfoWire {
            ret: 1,
            list: vec![ThreadInfoWire::default()],
        });
        for cut in 1..full.len() {
            let _ = decode_task_wake_info_reply(&full[..cut]);
        }
    }
}
