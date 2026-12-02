// The method bodies that are more than a candidate-list walk.
//
// Everything expressible as "walk these nodes in order" lives in nodes.rs and
// is executed generically. What is left is here: the two memory walks, the
// kernel-version parse, the bool-from-scan coercion, the f2fs directory
// listing and the osvelte constant.

use crate::io_shim;
use crate::nodeconv;
use crate::nodes::Plan;
use crate::parcelables::{osvelte_version, stat_ret, ProcMemStat, ProcMemStatRet};

/// Sum one field of a smaps dump, in kB. `None` when the field is absent —
/// which the caller turns into 0, matching the C++ which tested `< 0`.
pub fn sum_smaps_field(text: &str, key: &str) -> Option<i64> {
    let mut total: i64 = 0;
    let mut found = false;
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let rest = rest.trim_start_matches([' ', '\t']);
        let digits: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        if digits.is_empty() {
            continue;
        }
        if let Ok(value) = digits.parse::<i64>() {
            total += value;
            found = true;
        }
    }
    if found {
        Some(total)
    } else {
        None
    }
}

/// Maximum processes enumerated when `readMemoryByPids` receives an empty slice
/// or `readMemoryByUids` scans `/proc` (matches donor 0x190 = 400 cap).
pub const MAX_PROC_ENUM: usize = 400;

/// Build a record from a `smaps`/`smaps_rollup` dump. Absent fields read 0.
fn stat_from_smaps(
    pid: i32,
    comm: String,
    oom_score_adj: u16,
    uid: i32,
    ppid: i32,
    vss: i32,
    nr_fds: i32,
    dump: &str,
) -> ProcMemStat {
    let file_kb = sum_smaps_field(dump, "Pss_File:")
        .or_else(|| sum_smaps_field(dump, "FilePmdMapped:"))
        .unwrap_or(0)
        .max(0) as i32;
    let shmem_kb = sum_smaps_field(dump, "Pss_Shmem:")
        .or_else(|| sum_smaps_field(dump, "ShmemPmdMapped:"))
        .unwrap_or(0)
        .max(0) as i32;
    ProcMemStat {
        pid,
        comm,
        oom_score_adj,
        nr_fds,
        uid,
        ppid,
        vss,
        pss: sum_smaps_field(dump, "Pss:").unwrap_or(0).max(0) as i32,
        swap: sum_smaps_field(dump, "Swap:").unwrap_or(0).max(0) as i32,
        swap_rss: sum_smaps_field(dump, "SwapPss:").unwrap_or(0).max(0) as i32,
        anon: sum_smaps_field(dump, "Anonymous:").unwrap_or(0).max(0) as i32,
        file: file_kb,
        shmem: shmem_kb,
        ..Default::default()
    }
}

fn read_process_comm(pid: i32) -> String {
    io_shim::read(&format!("/proc/{}/comm", pid))
        .trim_end_matches(['\n', '\r'])
        .to_string()
}

/// Donor (0x255f0) bit-casts signed int16_t `oom_score_adj` (-1000..+1000) into
/// AIDL `char` (`u16`) via raw 16-bit load/store; negative values must NOT be
/// clamped to 0.
fn read_process_oom_score_adj(pid: i32) -> u16 {
    let text = io_shim::read(&format!("/proc/{}/oom_score_adj", pid));
    if text.is_empty() {
        return 0;
    }
    let clamped = nodeconv::parse_leading_int(&text).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
    clamped as u16
}

fn read_process_status_fields(status: &str) -> (i32, i32, i32) {
    (
        parse_status_uid(status).unwrap_or(0),
        parse_status_ppid(status).unwrap_or(0),
        parse_status_int(status, "VmSize:").unwrap_or(0).max(0),
    )
}

/// Donor `Performance::readMemoryByPids` flag bitmask (verified at 0x25564..0x25684):
/// bit 11 (`0x800`) requests `nrFds`; bits 0..6 + 11 are metadata-only (no smaps needed).
pub const MEM_FLAG_NR_FDS: i32 = 1 << 11;
const MEM_FLAG_META_ONLY_MASK: i32 =
    (1 << 0) | (1 << 1) | (1 << 2) | (1 << 3) | (1 << 4) | (1 << 5) | (1 << 6) | MEM_FLAG_NR_FDS;

fn read_proc_mem_stat(pid: i32, preloaded_status: Option<&str>, flag: i32) -> Option<ProcMemStat> {
    if pid <= 0 {
        return None;
    }
    let want_fds = flag == 0 || (flag & MEM_FLAG_NR_FDS) != 0;
    let want_smaps = flag == 0 || (flag & !MEM_FLAG_META_ONLY_MASK) != 0;
    let owned_status;
    let status = match preloaded_status {
        Some(s) => s,
        None => {
            owned_status = io_shim::read(&format!("/proc/{}/status", pid));
            &owned_status
        }
    };
    let dump = if want_smaps {
        let rollup = io_shim::read(&format!("/proc/{}/smaps_rollup", pid));
        if rollup.is_empty() {
            io_shim::read(&format!("/proc/{}/smaps", pid))
        } else {
            rollup
        }
    } else {
        String::new()
    };
    let comm = read_process_comm(pid);
    let oom_score_adj = read_process_oom_score_adj(pid);
    let (uid, ppid, vss) = read_process_status_fields(status);
    let nr_fds = if want_fds {
        io_shim::count_dir_entries(&format!("/proc/{}/fd", pid))
    } else {
        0
    };

    if !want_smaps {
        if status.is_empty() && comm.is_empty() {
            return None;
        }
        return Some(ProcMemStat {
            pid,
            comm,
            oom_score_adj,
            nr_fds,
            uid,
            ppid,
            vss,
            ..Default::default()
        });
    }

    if dump.is_empty() {
        return stat_from_statm(pid, comm, oom_score_adj, uid, ppid, nr_fds);
    }
    Some(stat_from_smaps(
        pid,
        comm,
        oom_score_adj,
        uid,
        ppid,
        vss,
        nr_fds,
        &dump,
    ))
}

/// `readMemoryByPids` — per-process memory.
///
/// Verified against ColorOS 17 donor `Performance::readMemoryByPids` (0x25268..0x25684):
///   * `status == 0` on success (`1` on error)
///   * empty `pids` enumerates `/proc/<pid>` up to `MAX_PROC_ENUM` (400)
///   * `pid <= 0` is skipped safely
///   * `flag == 0` collects all fields; non-zero `flag` skips `/proc/<pid>/fd`
///     unless bit 11 (`0x800`) is set and skips `smaps_rollup` for metadata-only flags
pub fn read_memory_by_pids(pids: &[i32], flag: i32) -> ProcMemStatRet {
    let mut stats: Vec<ProcMemStat> = Vec::new();
    if pids.is_empty() {
        for name in io_shim::numeric_dirs("/proc") {
            if stats.len() >= MAX_PROC_ENUM {
                break;
            }
            if let Ok(pid) = name.parse::<i32>() {
                if let Some(st) = read_proc_mem_stat(pid, None, flag) {
                    stats.push(st);
                }
            }
        }
        return stat_ret(0, stats);
    }
    for pid in pids.iter().copied() {
        if let Some(st) = read_proc_mem_stat(pid, None, flag) {
            stats.push(st);
        }
    }
    stat_ret(0, stats)
}

/// statm: size resident shared text lib data dt, in pages. PSS is not in statm,
/// so it stays 0 — reporting an RSS-sized number as PSS would be a lie.
fn stat_from_statm(
    pid: i32,
    comm: String,
    oom_score_adj: u16,
    uid: i32,
    ppid: i32,
    nr_fds: i32,
) -> Option<ProcMemStat> {
    let text = io_shim::read(&format!("/proc/{}/statm", pid));
    if text.is_empty() {
        return None;
    }
    let fields: Vec<i64> = text
        .split_whitespace()
        .filter_map(|f| f.parse::<i64>().ok())
        .collect();
    if fields.len() < 3 {
        return None;
    }
    let page_kib = io_shim::page_kib();
    Some(ProcMemStat {
        pid,
        comm,
        oom_score_adj,
        nr_fds,
        uid,
        ppid,
        vss: fields[0].saturating_mul(page_kib) as i32,
        file: fields[2].saturating_mul(page_kib) as i32,
        pss: 0,
        ..Default::default()
    })
}

/// `readMemoryByUids` — per-process memory for every process owned by any uid
/// in `uids`, matching ColorOS 17 donor `Performance::readMemoryByUids`:
///   * `status == 0` on success (`1` on error)
///   * one `ProcMemStat` record per matching process (capped at `MAX_PROC_ENUM`)
pub fn read_memory_by_uids(uids: &[i32], flag: i32) -> ProcMemStatRet {
    if uids.is_empty() {
        return stat_ret(0, Vec::new());
    }
    let mut stats: Vec<ProcMemStat> = Vec::new();
    for name in io_shim::numeric_dirs("/proc") {
        if stats.len() >= MAX_PROC_ENUM {
            break;
        }
        let Ok(pid) = name.parse::<i32>() else {
            continue;
        };
        let status = io_shim::read(&format!("/proc/{}/status", name));
        let Some(uid) = parse_status_uid(&status) else {
            continue;
        };
        if !uids.contains(&uid) {
            continue;
        }
        if let Some(st) = read_proc_mem_stat(pid, Some(&status), flag) {
            stats.push(st);
        }
    }
    stat_ret(0, stats)
}

/// The first value on a `Uid:` line — real uid, which is the one memcg
/// accounting by uid has always meant.
fn parse_status_uid(status: &str) -> Option<i32> {
    parse_status_int(status, "Uid:")
}

fn parse_status_ppid(status: &str) -> Option<i32> {
    parse_status_int(status, "PPid:")
}

fn parse_status_int(status: &str, prefix: &str) -> Option<i32> {
    for line in status.lines() {
        let Some(rest) = line.strip_prefix(prefix) else {
            continue;
        };
        let first = rest.split_whitespace().next()?;
        return first.parse::<i32>().ok();
    }
    None
}

/// Valid CPU frequency policy IDs on Samsung Galaxy A52s 5G (SM7325):
///   * policy0: cpus 0-3 (300000..1804800 kHz)
///   * policy4: cpus 4-6 (691200..2400000 kHz)
///   * policy7: cpu  7   (806400..2400000 kHz)
pub const A52S_CPU_POLICIES: &[i32] = &[0, 4, 7];

/// Validate and apply a CPU frequency governor on A52s SM7325 policies.
///
/// Verified against ColorOS 17 donor `Performance::setFreqGoverner` (0x27b30..0x27dfc):
///   * empty `policies` -> returns `0`
///   * negative policy entries are skipped
///   * invalid/non-SM7325 policy -> returns `-ENOENT` (`-2`)
///   * empty/whitespace/unsupported governor -> returns `-EINVAL` (`-22`)
///   * sysfs open/write failure -> returns `-errno`
///   * all writes succeed -> returns `0`
pub fn set_freq_governor(gov: &str, policies: &[i32]) -> i32 {
    const ERR_NOENT: i32 = -2;
    const ERR_INVAL: i32 = -22;

    if policies.is_empty() {
        return 0;
    }
    let gov = gov.trim();
    if gov.is_empty() || gov.contains(char::is_whitespace) {
        return ERR_INVAL;
    }
    for &policy in policies {
        if policy < 0 {
            continue;
        }
        if !A52S_CPU_POLICIES.contains(&policy) {
            return ERR_NOENT;
        }
        let avail_path = format!(
            "/sys/devices/system/cpu/cpufreq/policy{}/scaling_available_governors",
            policy
        );
        let avail = io_shim::read(&avail_path);
        if avail.is_empty() {
            return ERR_NOENT;
        }
        if !avail.split_whitespace().any(|tok| tok == gov) {
            return ERR_INVAL;
        }
        let gov_path = format!(
            "/sys/devices/system/cpu/cpufreq/policy{}/scaling_governor",
            policy
        );
        if let Err(rc) = io_shim::write_errno(&gov_path, gov) {
            return rc;
        }
    }
    0
}

fn resolve_userdata_f2fs_dev() -> Option<String> {
    std::fs::read_link(io_shim::resolve(std::path::Path::new(
        "/dev/block/by-name/userdata",
    )))
    .ok()
    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
    .filter(|s| !s.is_empty())
}

/// Read F2FS storage feature stats dynamically from the active userdata block
/// device (`/dev/block/by-name/userdata` -> `/sys/fs/f2fs/<dev>/{sec_fs_stat,features}`).
pub fn read_storage_feature() -> String {
    let read_dev = |dev: &str| -> Option<String> {
        let stat = io_shim::read(&format!("/sys/fs/f2fs/{}/sec_fs_stat", dev));
        if !stat.is_empty() {
            return Some(stat);
        }
        let feat = io_shim::read(&format!("/sys/fs/f2fs/{}/features", dev));
        if !feat.is_empty() {
            return Some(feat);
        }
        None
    };

    if let Some(dev) = resolve_userdata_f2fs_dev() {
        if let Some(out) = read_dev(&dev) {
            return out;
        }
    }
    for dev in io_shim::list_dir("/sys/fs/f2fs").lines() {
        if dev.is_empty() || dev.starts_with("loop") {
            continue;
        }
        if let Some(out) = read_dev(dev) {
            return out;
        }
    }
    String::new()
}

/// Read `moved_blocks_foreground + moved_blocks_background` from the active
/// F2FS userdata sysfs directory (`/sys/fs/f2fs/<dev>/`), matching the ColorOS
/// 17 donor `Performance::getF2fsMovedBlks` decimal string output.
pub fn f2fs_moved_blocks() -> String {
    let read_pair = |dev: &str| -> Option<i64> {
        let fg = io_shim::read(&format!("/sys/fs/f2fs/{}/moved_blocks_foreground", dev));
        let bg = io_shim::read(&format!("/sys/fs/f2fs/{}/moved_blocks_background", dev));
        if fg.is_empty() && bg.is_empty() {
            return None;
        }
        let fg_v = nodeconv::parse_leading_int(&fg).max(0) as i64;
        let bg_v = nodeconv::parse_leading_int(&bg).max(0) as i64;
        Some(fg_v.saturating_add(bg_v))
    };

    if let Some(dev) = resolve_userdata_f2fs_dev() {
        if let Some(total) = read_pair(&dev) {
            return total.to_string();
        }
    }

    // Fallback: scan /sys/fs/f2fs/ for the partition with the largest moved count
    // (userdata is the largest writable F2FS partition on A52s).
    let mut best: Option<i64> = None;
    for dev in io_shim::list_dir("/sys/fs/f2fs").lines() {
        if dev.is_empty() || dev.starts_with("loop") {
            continue;
        }
        if let Some(total) = read_pair(dev) {
            best = Some(best.map_or(total, |prev| prev.max(total)));
        }
    }
    best.map(|v| v.to_string()).unwrap_or_default()
}

/// Run a plan that is not a plain candidate walk.
///
/// Returns `None` for plans that the generic executor in hal.rs handles, so a
/// new special case has to be added here deliberately rather than silently
/// falling through to a zero.
pub fn run_special(plan: &Plan) -> Option<SpecialResult> {
    match plan.method {
        "getKernelVersion" => Some(SpecialResult::Int(nodeconv::kernel_version(plan.nodes))),
        "isJankTaskTrackEnable" => Some(SpecialResult::Bool(
            nodeconv::read_int_scan_first(plan.nodes) != 0,
        )),
        "getF2fsMovedBlks" => Some(SpecialResult::String(f2fs_moved_blocks())),
        "readStorageFeature" => Some(SpecialResult::String(read_storage_feature())),
        "readOsvelteVersion" => {
            // ColorOS 17 donor returns status=0 on success, 1 on missing /dev/osvelte;
            // Athena's memory releaser branches on major/minor (1.0 fallback).
            Some(SpecialResult::Osvelte(osvelte_version(0, 1, 0)))
        }
        _ => None,
    }
}

pub enum SpecialResult {
    Int(i32),
    Bool(bool),
    String(String),
    Osvelte(crate::parcelables::OsvelteVersionRet),
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROLLUP: &str = "\
00400000-004a2000 r--p 00000000 fd:01 1234  /system/bin/app
Rss:                 120 kB
Pss:                 100 kB
Pss_Anon:             80 kB
Pss_File:             14 kB
Pss_Shmem:             6 kB
Shared_Clean:         10 kB
Shared_Dirty:          5 kB
Private_Clean:        20 kB
Private_Dirty:        65 kB
Swap:                 16 kB
SwapPss:               8 kB
Anonymous:            80 kB
FilePmdMapped:        24 kB
ShmemPmdMapped:        4 kB
";

    #[test]
    fn smaps_fields_sum_and_the_anon_prefix_does_not_hijack_pss() {
        // "Pss_Anon:" starts with "Pss:"? No — it starts with "Pss_". A naive
        // prefix test on "Pss" would double count; the key includes the colon.
        assert_eq!(sum_smaps_field(ROLLUP, "Pss:"), Some(100));
        assert_eq!(sum_smaps_field(ROLLUP, "Pss_File:"), Some(14));
        assert_eq!(sum_smaps_field(ROLLUP, "Pss_Shmem:"), Some(6));
        assert_eq!(sum_smaps_field(ROLLUP, "Rss:"), Some(120));
        assert_eq!(sum_smaps_field(ROLLUP, "Anonymous:"), Some(80));
        assert_eq!(sum_smaps_field(ROLLUP, "FilePmdMapped:"), Some(24));
    }

    #[test]
    fn a_multi_segment_dump_sums_every_occurrence() {
        let dump = "Rss: 10 kB\nRss: 20 kB\nRss: 3 kB\n";
        assert_eq!(sum_smaps_field(dump, "Rss:"), Some(33));
    }

    #[test]
    fn an_absent_field_is_none() {
        assert_eq!(sum_smaps_field(ROLLUP, "KernelStack:"), None);
    }

    #[test]
    fn stat_from_smaps_maps_every_field() {
        let stat = stat_from_smaps(99, "app".into(), (-1000i16) as u16, 1000, 1, 4096, 12, ROLLUP);
        assert_eq!(stat.oom_score_adj as i16, -1000);
        assert_eq!(stat.nr_fds, 12);
        assert_eq!(stat.vss, 4096);
        assert_eq!(stat.uid, 1000);
        assert_eq!(stat.ppid, 1);
        assert_eq!(stat.pss, 100);
        assert_eq!(stat.swap, 16);
        assert_eq!(stat.swap_rss, 8);
        assert_eq!(stat.anon, 80);
        assert_eq!(stat.file, 14);
        assert_eq!(stat.shmem, 6);
    }

    #[test]
    fn status_uid_reads_the_real_uid() {
        let status = "Name:\tcom.example\nUid:\t10123\t10123\t10123\t10123\nGid:\t10123\t10123\t10123\t10123\n";
        assert_eq!(parse_status_uid(status), Some(10123));
    }

    #[test]
    fn status_without_a_uid_line_is_none() {
        assert_eq!(parse_status_uid("Name:\tkernel\n"), None);
    }

    #[test]
    fn read_memory_by_pids_walks_real_proc_files() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_core_pids");
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(format!("{}/proc/4242/fd", root)).unwrap();
        io_shim::set_test_root(root);
        std::fs::write(format!("{}/proc/4242/smaps_rollup", root), ROLLUP).unwrap();
        std::fs::write(format!("{}/proc/4242/comm", root), "stress-ng\n").unwrap();
        std::fs::write(format!("{}/proc/4242/oom_score_adj", root), "-600\n").unwrap();
        std::fs::write(
            format!("{}/proc/4242/status", root),
            "Uid:\t1000\nPPid:\t1\nVmSize:\t123456 kB\n",
        )
        .unwrap();
        std::fs::write(format!("{}/proc/4242/fd/0", root), "").unwrap();
        std::fs::write(format!("{}/proc/4242/fd/1", root), "").unwrap();

        let ret = read_memory_by_pids(&[4242], 0);
        assert_eq!(ret.status, 0, "donor status 0 means success");
        assert_eq!(ret.arr_ms.len(), 1);
        assert_eq!(ret.arr_ms[0].pid, 4242);
        assert_eq!(ret.arr_ms[0].comm, "stress-ng");
        assert_eq!(ret.arr_ms[0].oom_score_adj as i16, -600);
        assert_eq!(ret.arr_ms[0].uid, 1000);
        assert_eq!(ret.arr_ms[0].ppid, 1);
        assert_eq!(ret.arr_ms[0].vss, 123456);
        assert_eq!(ret.arr_ms[0].nr_fds, 2);
        assert_eq!(ret.arr_ms[0].pss, 100);
        assert_eq!(ret.arr_ms[0].file, 14);
        assert_eq!(ret.arr_ms[0].shmem, 6);

        // Metadata-only flag (without bit 11 nrFds or smaps bits) skips /fd and smaps
        let meta = read_memory_by_pids(&[4242], 0x03);
        assert_eq!(meta.status, 0);
        assert_eq!(meta.arr_ms.len(), 1);
        assert_eq!(meta.arr_ms[0].nr_fds, 0);
        assert_eq!(meta.arr_ms[0].pss, 0);
        assert_eq!(meta.arr_ms[0].vss, 123456);

        // Explicit bit 11 (MEM_FLAG_NR_FDS) collects nr_fds without smaps
        let with_fds = read_memory_by_pids(&[4242], 0x03 | MEM_FLAG_NR_FDS);
        assert_eq!(with_fds.status, 0);
        assert_eq!(with_fds.arr_ms.len(), 1);
        assert_eq!(with_fds.arr_ms[0].nr_fds, 2);
        assert_eq!(with_fds.arr_ms[0].pss, 0);

        // Empty pids list enumerates all /proc/<pid> entries (donor 0x252b8)
        let all = read_memory_by_pids(&[], 0);
        assert_eq!(all.status, 0);
        assert_eq!(all.arr_ms.len(), 1);
        assert_eq!(all.arr_ms[0].pid, 4242);

        // Non-positive pids are skipped safely
        let bad = read_memory_by_pids(&[-1, 0], 0);
        assert_eq!(bad.status, 0);
        assert!(bad.arr_ms.is_empty());

        io_shim::clear_test_root();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn an_unreadable_pid_is_skipped_not_fatal() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_core_pids_missing");
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(format!("{}/proc", root)).unwrap();
        io_shim::set_test_root(root);
        let ret = read_memory_by_pids(&[1], 0);
        assert_eq!(ret.status, 0);
        assert!(ret.arr_ms.is_empty());
        io_shim::clear_test_root();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn statm_fallback_reports_vss_and_no_pss() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_core_statm");
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(format!("{}/proc/777", root)).unwrap();
        io_shim::set_test_root(root);
        // size resident shared text lib data dt — 1000 pages vss, 10 shared
        std::fs::write(format!("{}/proc/777/statm", root), "1000 100 10 5 0 20 0\n").unwrap();
        let ret = read_memory_by_pids(&[777], 0);
        assert_eq!(ret.status, 0);
        assert_eq!(ret.arr_ms.len(), 1);
        let page_kib = io_shim::page_kib();
        assert_eq!(ret.arr_ms[0].vss, (1000 * page_kib) as i32);
        assert_eq!(ret.arr_ms[0].file, (10 * page_kib) as i32);
        assert_eq!(ret.arr_ms[0].pss, 0);
        io_shim::clear_test_root();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn read_memory_by_uids_returns_per_process_records_matching_uids() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_core_uids");
        let _ = std::fs::remove_dir_all(root);
        for pid in ["100", "101", "200"] {
            std::fs::create_dir_all(format!("{}/proc/{}", root, pid)).unwrap();
        }
        io_shim::set_test_root(root);
        std::fs::write(
            format!("{}/proc/100/status", root),
            "Name:\ta\nUid:\t10123\t10123\t10123\t10123\nPPid:\t1\n",
        )
        .unwrap();
        std::fs::write(format!("{}/proc/100/comm", root), "proc_a\n").unwrap();
        std::fs::write(
            format!("{}/proc/101/status", root),
            "Name:\tb\nUid:\t10123\t10123\t10123\t10123\nPPid:\t1\n",
        )
        .unwrap();
        std::fs::write(format!("{}/proc/101/comm", root), "proc_b\n").unwrap();
        std::fs::write(
            format!("{}/proc/200/status", root),
            "Name:\tc\nUid:\t10999\t10999\t10999\t10999\nPPid:\t1\n",
        )
        .unwrap();
        std::fs::write(format!("{}/proc/200/comm", root), "proc_c\n").unwrap();
        std::fs::write(
            format!("{}/proc/100/smaps_rollup", root),
            "Anonymous: 10 kB\nPss: 8 kB\n",
        )
        .unwrap();
        std::fs::write(
            format!("{}/proc/101/smaps_rollup", root),
            "Anonymous: 20 kB\nPss: 16 kB\n",
        )
        .unwrap();
        std::fs::write(
            format!("{}/proc/200/smaps_rollup", root),
            "Anonymous: 40 kB\nPss: 32 kB\n",
        )
        .unwrap();
        // a non-numeric /proc entry must be ignored
        std::fs::create_dir_all(format!("{}/proc/sys", root)).unwrap();

        let ret = read_memory_by_uids(&[10123, 10999, 55555], 0);
        assert_eq!(ret.status, 0);
        assert_eq!(ret.arr_ms.len(), 3, "one record per matching process");
        assert_eq!(ret.arr_ms[0].pid, 100);
        assert_eq!(ret.arr_ms[0].uid, 10123);
        assert_eq!(ret.arr_ms[0].comm, "proc_a");
        assert_eq!(ret.arr_ms[0].anon, 10);
        assert_eq!(ret.arr_ms[0].pss, 8);
        assert_eq!(ret.arr_ms[1].pid, 101);
        assert_eq!(ret.arr_ms[1].uid, 10123);
        assert_eq!(ret.arr_ms[1].comm, "proc_b");
        assert_eq!(ret.arr_ms[2].pid, 200);
        assert_eq!(ret.arr_ms[2].uid, 10999);

        io_shim::clear_test_root();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn read_memory_by_uids_of_nothing_returns_nothing() {
        let ret = read_memory_by_uids(&[], 0);
        assert_eq!(ret.status, 0);
        assert!(ret.arr_ms.is_empty());
    }

    #[test]
    fn f2fs_moved_blocks_sums_foreground_and_background_on_a52s() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_core_f2fs");
        let _ = std::fs::remove_dir_all(root);
        std::fs::create_dir_all(format!("{}/sys/fs/f2fs/sda34", root)).unwrap();
        std::fs::create_dir_all(format!("{}/sys/fs/f2fs/loop0", root)).unwrap();
        io_shim::set_test_root(root);

        std::fs::write(format!("{}/sys/fs/f2fs/sda34/moved_blocks_foreground", root), "120\n").unwrap();
        std::fs::write(format!("{}/sys/fs/f2fs/sda34/moved_blocks_background", root), "47251\n").unwrap();
        std::fs::write(format!("{}/sys/fs/f2fs/sda34/sec_fs_stat", root), "\"F_VER\":\"3\"\n").unwrap();
        std::fs::write(format!("{}/sys/fs/f2fs/loop0/moved_blocks_background", root), "999999\n").unwrap();

        assert_eq!(f2fs_moved_blocks(), "47371");
        assert_eq!(read_storage_feature(), "\"F_VER\":\"3\"\n");

        io_shim::clear_test_root();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn set_freq_governor_validates_a52s_policies_and_available_governors() {
        let _g = io_shim::test_lock();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/target/test_tmp/perf_core_gov");
        let _ = std::fs::remove_dir_all(root);
        for p in [0, 4, 6, 7] {
            let dir = format!("{}/sys/devices/system/cpu/cpufreq/policy{}", root, p);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                format!("{}/scaling_available_governors", dir),
                "conservative powersave performance schedutil \n",
            )
            .unwrap();
            std::fs::write(format!("{}/scaling_governor", dir), "schedutil").unwrap();
        }
        io_shim::set_test_root(root);

        // Empty list returns 0; negative entries skipped; valid SM7325 policies succeed
        assert_eq!(set_freq_governor("performance", &[]), 0);
        assert_eq!(set_freq_governor("performance", &[-1, 0, 7]), 0);
        assert_eq!(
            std::fs::read_to_string(format!(
                "{}/sys/devices/system/cpu/cpufreq/policy0/scaling_governor",
                root
            ))
            .unwrap(),
            "performance"
        );
        assert_eq!(
            std::fs::read_to_string(format!(
                "{}/sys/devices/system/cpu/cpufreq/policy7/scaling_governor",
                root
            ))
            .unwrap(),
            "performance"
        );
        // Non-SM7325 policy (6) must return -ENOENT (-2) and NOT be modified
        assert_eq!(set_freq_governor("performance", &[6]), -2);
        assert_eq!(
            std::fs::read_to_string(format!(
                "{}/sys/devices/system/cpu/cpufreq/policy4/scaling_governor",
                root
            ))
            .unwrap(),
            "schedutil"
        );
        assert_eq!(
            std::fs::read_to_string(format!(
                "{}/sys/devices/system/cpu/cpufreq/policy6/scaling_governor",
                root
            ))
            .unwrap(),
            "schedutil"
        );

        // Unsupported governor must return -EINVAL (-22) and NOT touch policy0
        assert_eq!(set_freq_governor("walt_sd8elite", &[0, 4, 7]), -22);
        assert_eq!(set_freq_governor("", &[0]), -22);
        assert_eq!(
            std::fs::read_to_string(format!(
                "{}/sys/devices/system/cpu/cpufreq/policy0/scaling_governor",
                root
            ))
            .unwrap(),
            "performance"
        );

        io_shim::clear_test_root();
        let _ = std::fs::remove_dir_all(root);
    }
}