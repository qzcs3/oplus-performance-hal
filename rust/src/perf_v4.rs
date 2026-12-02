// Appended V2-V5 transactions (codes 170-175) for the OPlus Performance HAL.
//
// Ground truth verified via ghidra-cli against the ColorOS 17 donor
// `vendor-oplus-hardware-performance-V1-service` and
// `vendor.oplus.hardware.performance-V5-ndk.so` (hash ae5dbae1...):
//   * 170: setWakeSeedThread(String, bool, bool) -> int
//   * 171: getWakeThreadsAffinityOrdered(String, int) -> TaskWakeInfo
//   * 172: setExtSchedProp(String, String) -> void (always STATUS_OK even if node absent)
//   * 173: readMMParameters(MmWatermarkScale) -> String ("-ERROR" if scale != 0 or read fails)
//   * 174: writeMMParameters(MmWatermarkScale, String) -> int (-22 if scale != 0 or value invalid)
//   * 175: writeHoraeQmi(String) -> int (writes /proc/horae_qmi; -2 if open fails)
//
// All file I/O routes through `crate::io_shim::resolve` so every method is
// host-testable against a fake fixture root.

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::io_shim;

pub const NODE_RT_INFO: &str = "/proc/waker_identify/rt_info";
pub const NODE_WAKER_INFO: &str = "/proc/waker_identify/waker_info";
pub const NODE_SCHED_PROP: &str = "/proc/oplus_scheduler/sched_assist/sched_prop";
pub const NODE_WATERMARK: &str = "/proc/sys/vm/watermark_scale_factor";
pub const NODE_HORAE_QMI: &str = "/proc/horae_qmi";

/// TaskWakeInfo.ret: 1 on a successful query, -1 when the node has no data.
pub const WAKE_RET_OK: i32 = 1;
pub const WAKE_RET_ERR: i32 = -1;

/// -EINVAL, the donor's answer for an unsupported MmWatermarkScale / value.
pub const MM_EINVAL: i32 = -22;

/// ColorOS 17 donor sentinel for readMMParameters when scale != 0 or read fails.
pub const MM_READ_ERROR: &str = "-ERROR";

/// Valid Linux kernel range for /proc/sys/vm/watermark_scale_factor (mm/page_alloc.c).
pub const MM_WATERMARK_MIN: i32 = 1;
pub const MM_WATERMARK_MAX: i32 = 1000;

/// ColorOS 17 donor sentinel for writeHoraeQmi when open(/proc/horae_qmi) fails (-ENOENT).
pub const HORAE_OPEN_ERR: i32 = -2;

/// One ThreadInfo record. Field order is the V5 writeToParcel order:
/// pid, tid, SourcePid, utils, nice, WakeCnt, totalWakeCnt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadInfo {
    pub pid: i32,
    pub tid: i32,
    pub source_pid: i32,
    pub utils: i32,
    pub nice: i32,
    pub wake_cnt: i32,
    pub total_wake_cnt: i32,
}

/// The reply of getWakeThreadsAffinityOrdered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskWakeInfo {
    pub ret: i32,
    pub list: Vec<ThreadInfo>,
}

/// C `atoi` for a single field: optional sign, leading decimal digits, no
/// digits => 0. The donor parses every node field with atoi.
pub fn atoi(field: &str) -> i32 {
    let s = field.trim_start();
    let (sign, digits) = match s.as_bytes().first() {
        Some(b'-') => (-1i32, &s[1..]),
        Some(b'+') => (1i32, &s[1..]),
        _ => (1i32, s),
    };
    let n: i64 = digits
        .bytes()
        .take_while(|b| b.is_ascii_digit())
        .fold(0i64, |acc, b| acc.saturating_mul(10) + i64::from(b - b'0'));
    (n.min(i32::MAX as i64) as i32).wrapping_mul(sign)
}

/// setWakeSeedThread builds `handle;arg2;arg1` (verified in donor decompile:
/// the second boolean selects the first ";0"/";1", the first boolean the second).
pub fn wake_seed_message(handle: &str, arg1: bool, arg2: bool) -> String {
    format!(
        "{};{};{}",
        handle,
        if arg2 { '1' } else { '0' },
        if arg1 { '1' } else { '0' }
    )
}

/// setExtSchedProp writes the two string parameters separated by a space.
pub fn sched_prop_message(first: &str, second: &str) -> String {
    format!("{} {}", first, second)
}

/// Parse the lines of /proc/waker_identify/waker_info into a TaskWakeInfo.
pub fn parse_wake_threads(text: &str, limit: i32) -> TaskWakeInfo {
    let err = TaskWakeInfo {
        ret: WAKE_RET_ERR,
        list: Vec::new(),
    };
    if limit < 0 {
        return err;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed == "NULL" {
        return err;
    }
    if limit == 0 {
        return TaskWakeInfo {
            ret: WAKE_RET_OK,
            list: Vec::new(),
        };
    }
    let mut list = Vec::new();
    for line in trimmed.lines() {
        let f: Vec<&str> = line.split(';').collect();
        if f.len() < 7 {
            continue;
        }
        list.push(ThreadInfo {
            pid: atoi(f[0]),
            tid: atoi(f[1]),
            source_pid: atoi(f[4]),
            utils: atoi(f[3]),
            nice: atoi(f[5]),
            wake_cnt: atoi(f[6]),
            total_wake_cnt: atoi(f[2]),
        });
        if list.len() as i32 >= limit {
            break;
        }
    }
    TaskWakeInfo {
        ret: WAKE_RET_OK,
        list,
    }
}

/// Argument validation for writeMMParameters. Only scale 0 (watermark_scale_factor)
/// with a strict integer in the Linux kernel's valid range [1, 1000] (no trailing
/// garbage like "100abc") is accepted; everything else returns -EINVAL (-22).
pub fn mm_value_valid(scale: i32, value: &str) -> bool {
    if scale != 0 {
        return false;
    }
    match value.trim().parse::<i32>() {
        Ok(v) => (MM_WATERMARK_MIN..=MM_WATERMARK_MAX).contains(&v),
        Err(_) => false,
    }
}

fn write_node(path: &str, value: &str) -> Result<usize, i32> {
    let full = io_shim::resolve(Path::new(path));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .open(&full)
        .map_err(|e| -e.raw_os_error().unwrap_or(2))?;
    file.write(value.as_bytes())
        .map_err(|e| -e.raw_os_error().unwrap_or(1))
}

fn read_node(path: &str) -> Result<String, i32> {
    let full = io_shim::resolve(Path::new(path));
    fs::read_to_string(&full).map_err(|e| -e.raw_os_error().unwrap_or(2))
}

/// 170: write the composed seed message to rt_info, then read back the integer.
/// On A52s (no /proc/waker_identify/rt_info), returns -ENOENT (-2) matching donor.
pub fn set_wake_seed_thread(handle: &str, arg1: bool, arg2: bool) -> i32 {
    let message = wake_seed_message(handle, arg1, arg2);
    if let Err(rc) = write_node(NODE_RT_INFO, &message) {
        return rc;
    }
    match read_node(NODE_RT_INFO) {
        Ok(text) => atoi(text.trim()),
        Err(rc) => rc,
    }
}

/// 171: post the handle to waker_info, then parse the kernel's reply.
/// On A52s (no waker_info), returns TaskWakeInfo { ret: -1, list: [] }.
pub fn get_wake_threads_affinity_ordered(handle: &str, size: i32) -> TaskWakeInfo {
    if write_node(NODE_WAKER_INFO, handle).is_err() {
        return TaskWakeInfo {
            ret: WAKE_RET_ERR,
            list: Vec::new(),
        };
    }
    match read_node(NODE_WAKER_INFO) {
        Ok(text) => parse_wake_threads(&text, size),
        Err(_) => TaskWakeInfo {
            ret: WAKE_RET_ERR,
            list: Vec::new(),
        },
    }
}

/// 172: void method; donor logs on open/write failure and always returns AStatus::ok().
pub fn set_ext_sched_prop(first: &str, second: &str) -> Result<(), i32> {
    write_node(NODE_SCHED_PROP, &sched_prop_message(first, second)).map(|_| ())
}

/// 173: read /proc/sys/vm/watermark_scale_factor when scale == 0.
/// Matches ColorOS 17 donor: returns "-ERROR" for unsupported scale or read error.
pub fn read_mm_parameters(scale: i32) -> String {
    if scale != 0 {
        return MM_READ_ERROR.to_owned();
    }
    match read_node(NODE_WATERMARK) {
        Ok(text) => {
            let trimmed = text.trim_end_matches('\n');
            if trimmed.is_empty() {
                MM_READ_ERROR.to_owned()
            } else {
                trimmed.to_owned()
            }
        }
        Err(_) => MM_READ_ERROR.to_owned(),
    }
}

/// 174: write /proc/sys/vm/watermark_scale_factor when scale == 0 and value in 1..=1000.
/// Returns 0 on success, -22 (-EINVAL) for invalid scale/value, -errno on I/O failure.
pub fn write_mm_parameters(scale: i32, value: &str) -> i32 {
    if !mm_value_valid(scale, value) {
        return MM_EINVAL;
    }
    let normalized = atoi(value.trim()).to_string();
    match write_node(NODE_WATERMARK, &normalized) {
        Ok(_) => 0,
        Err(rc) => rc,
    }
}

/// 175 (V5): write to /proc/horae_qmi.
/// Matches ColorOS 17 donor `Performance::writeHoraeQmi`:
///   * open failure -> -2 (-ENOENT)
///   * write success -> bytes written (>= 0)
///   * write failure -> -1
pub fn write_horae_qmi(value: &str) -> i32 {
    let full = io_shim::resolve(Path::new(NODE_HORAE_QMI));
    let mut file = match fs::OpenOptions::new().write(true).open(&full) {
        Ok(f) => f,
        Err(_) => return HORAE_OPEN_ERR,
    };
    match file.write(value.as_bytes()) {
        Ok(n) => n as i32,
        Err(_) => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wake_seed_message_follows_donor_suffix_order() {
        assert_eq!(wake_seed_message("pkg", false, false), "pkg;0;0");
        assert_eq!(wake_seed_message("pkg", false, true), "pkg;1;0");
        assert_eq!(wake_seed_message("pkg", true, false), "pkg;0;1");
        assert_eq!(wake_seed_message("pkg", true, true), "pkg;1;1");
    }

    #[test]
    fn sched_prop_uses_a_space_separator() {
        assert_eq!(sched_prop_message("top", "0"), "top 0");
    }

    #[test]
    fn wake_lines_map_to_the_framework_field_order() {
        let text = "100;200;30;4;5;6;7\n101;201;31;41;51;61;71\n";
        let info = parse_wake_threads(text, 10);
        assert_eq!(info.ret, WAKE_RET_OK);
        assert_eq!(info.list.len(), 2);
        assert_eq!(
            info.list[0],
            ThreadInfo {
                pid: 100,
                tid: 200,
                source_pid: 5,
                utils: 4,
                nice: 6,
                wake_cnt: 7,
                total_wake_cnt: 30,
            }
        );
        assert_eq!(info.list[1].pid, 101);
    }

    #[test]
    fn wake_limit_null_and_negative_inputs() {
        let text = "1;2;3;4;5;6;7\n8;9;10;11;12;13;14\n";
        assert_eq!(parse_wake_threads(text, 1).list.len(), 1);
        assert_eq!(
            parse_wake_threads(text, 0),
            TaskWakeInfo {
                ret: WAKE_RET_OK,
                list: vec![]
            }
        );
        assert_eq!(parse_wake_threads("NULL", 8).ret, WAKE_RET_ERR);
        assert_eq!(parse_wake_threads(text, -1).ret, WAKE_RET_ERR);
    }

    #[test]
    fn atoi_matches_c_conversion() {
        assert_eq!(atoi("  42rest"), 42);
        assert_eq!(atoi("-7"), -7);
        assert_eq!(atoi("+9"), 9);
        assert_eq!(atoi("abc"), 0);
    }

    #[test]
    fn mm_validation_enforces_scale_and_kernel_bounds() {
        assert!(mm_value_valid(0, "1"));
        assert!(mm_value_valid(0, "25"));
        assert!(mm_value_valid(0, "150"));
        assert!(mm_value_valid(0, "1000"));
        assert!(!mm_value_valid(0, "1001"));
        assert!(!mm_value_valid(1, "150"));
        assert!(!mm_value_valid(-1, "150"));
        assert!(!mm_value_valid(0, "0"));
        assert!(!mm_value_valid(0, "-5"));
        assert!(!mm_value_valid(0, "junk"));
        assert!(!mm_value_valid(0, "100abc"));
        assert!(!mm_value_valid(0, "50 60"));
    }

    #[test]
    fn read_and_write_mm_parameters_match_donor_contract() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_v4_mm");
        let _ = fs::remove_dir_all(root);
        fs::create_dir_all(format!("{}/proc/sys/vm", root)).unwrap();
        io_shim::set_test_root(root);

        // Missing file -> "-ERROR"
        assert_eq!(read_mm_parameters(0), MM_READ_ERROR);
        assert_eq!(read_mm_parameters(1), MM_READ_ERROR);

        fs::write(format!("{}/proc/sys/vm/watermark_scale_factor", root), "25\n").unwrap();
        assert_eq!(read_mm_parameters(0), "25");
        assert_eq!(read_mm_parameters(1), MM_READ_ERROR);

        assert_eq!(write_mm_parameters(0, "150"), 0);
        assert_eq!(read_mm_parameters(0), "150");
        assert_eq!(write_mm_parameters(1, "150"), MM_EINVAL);
        assert_eq!(write_mm_parameters(0, "2000"), MM_EINVAL);
        assert_eq!(write_mm_parameters(0, "0"), MM_EINVAL);

        io_shim::clear_test_root();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn write_horae_qmi_returns_enoent_when_absent_and_byte_count_when_present() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_v5_horae");
        let _ = fs::remove_dir_all(root);
        fs::create_dir_all(format!("{}/proc", root)).unwrap();
        io_shim::set_test_root(root);

        // Absent node -> -2 (-ENOENT), matching donor Performance::writeHoraeQmi
        assert_eq!(write_horae_qmi("thermal 1"), HORAE_OPEN_ERR);

        // Present node -> writes payload and returns byte count
        fs::write(format!("{}/proc/horae_qmi", root), "").unwrap();
        assert_eq!(write_horae_qmi("thermal 1"), 9);
        assert_eq!(
            fs::read_to_string(format!("{}/proc/horae_qmi", root)).unwrap(),
            "thermal 1"
        );

        io_shim::clear_test_root();
        let _ = fs::remove_dir_all(root);
    }
}
