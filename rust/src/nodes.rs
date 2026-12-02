// Every node this HAL touches, keyed by method (codes 1..=169).
//
// Policy for ColorOS 17 on Samsung Galaxy A52s 5G (SM7325 / Adreno 642L /
// 5.4.302-NovaKernel):
//   * The original ColorOS 17 OPlus node is always the FIRST candidate.
//   * Verified A52s SM7325 / Adreno 642L / standard Linux nodes are used as
//     read-only fallbacks where semantically equivalent.
//   * ZERO MediaTek, Transsion, or SD8-Elite paths exist anywhere in this table.
//   * Methods targeting OPlus-only kernel control knobs with no safe A52s
//     equivalent never fall back to unrelated writable sysfs/proc nodes (e.g.
//     never write policy0/scaling_min_freq or /proc/uid_procstat/set).

/// What a method does to its nodes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    /// Return the first non-empty read.
    ReadString,
    /// Return the first read parsed as an integer, else 0.
    ReadInt,
    /// Return the first integer appearing anywhere in the text.
    ReadIntScan,
    /// Return whether any candidate exists.
    Exists,
    /// Write the string argument to the first node that accepts it.
    Write,
    /// Write the integer argument to the first node that accepts it.
    WriteInt,
    /// Read through `ProcReqHal` (first non-empty read goes in `proc`).
    ReadStruct,
    /// Multi-node, multi-step: not expressible as one table entry.
    Special,
    /// No device-visible effect; the return is a constant.
    Constant,
}

/// One method's node plan.
pub struct Plan {
    /// AIDL method name. The transaction code is the index into the AIDL
    /// declaration order plus one, so this is the identity used everywhere.
    pub method: &'static str,
    pub op: Op,
    /// Candidate paths. A `%s` is replaced by the method's string argument.
    pub nodes: &'static [&'static str],
}

/// The index. Declaration order is the frozen V1 transaction-code order 1..=169
/// and MUST NOT be reordered: AIDL assigns codes by declaration order, so any
/// shuffle breaks wire compatibility with ColorOS 17 V5 clients.
pub static NODE_TABLE: &[Plan] = &[
    Plan { method: "addAcmDirName", op: Op::Constant, nodes: &[] },
    Plan { method: "addAcmNomediaDirName", op: Op::Constant, nodes: &[] },
    Plan { method: "addAcmPkgName", op: Op::Constant, nodes: &[] },
    Plan { method: "addTaskTrackPid", op: Op::ReadInt, nodes: &["/proc/jank_info/cpu_jank_info/task_track"] },
    Plan { method: "clearTaskTrackGroup", op: Op::WriteInt, nodes: &["/proc/jank_info/cpu_jank_info/task_track"] },
    Plan { method: "delAcmDirName", op: Op::Constant, nodes: &[] },
    Plan { method: "delAcmNomediaDirName", op: Op::Constant, nodes: &[] },
    Plan { method: "delAcmPkgName", op: Op::Constant, nodes: &[] },
    Plan { method: "disableDamonReclaim", op: Op::ReadInt, nodes: &["/sys/module/damon_reclaim/parameters/enabled"] },
    Plan { method: "disableKmallocDebug", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/kmalloc_debug_enable"] },
    Plan { method: "disableMultiThreadOptimize", op: Op::ReadInt, nodes: &["/proc/sys/kernel/cpu_multi_thread"] },
    Plan { method: "disableProcessReclaim", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/process_reclaim_enable"] },
    Plan { method: "disableTaskCpustats", op: Op::ReadInt, nodes: &["/proc/task_info/task_cpustats/task_cpustats_enable"] },
    Plan { method: "disableTaskPlacementDecision", op: Op::ReadInt, nodes: &["/proc/task_info/task_sched_info/task_sched_info_enable"] },
    Plan { method: "disableVmallocDebug", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/vmalloc_debug_enable"] },
    Plan { method: "enableDamonReclaim", op: Op::ReadInt, nodes: &["/sys/module/damon_reclaim/parameters/enabled"] },
    Plan { method: "enableKmallocDebug", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/kmalloc_debug_enable"] },
    Plan { method: "enableMultiThreadOptimize", op: Op::ReadInt, nodes: &["/proc/sys/kernel/cpu_multi_thread"] },
    Plan { method: "enableProcessReclaim", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/process_reclaim_enable"] },
    Plan { method: "enableTaskCpustats", op: Op::ReadInt, nodes: &["/proc/task_info/task_cpustats/task_cpustats_enable"] },
    Plan { method: "enableTaskPlacementDecision", op: Op::ReadInt, nodes: &["/proc/task_info/task_sched_info/task_sched_info_enable"] },
    Plan { method: "enableVmallocDebug", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/vmalloc_debug_enable"] },
    Plan { method: "existMemMonitor", op: Op::Exists, nodes: &["/proc/memory_monitor", "/proc/oplus_mem/memory_monitor", "/proc/meminfo"] },
    Plan { method: "getAcmDirFlag", op: Op::Constant, nodes: &[] },
    Plan { method: "getAcmOpstat", op: Op::Constant, nodes: &[] },
    Plan { method: "getAcmPkgFlag", op: Op::Constant, nodes: &[] },
    // SM7325 exposes /sys/power/ddr/residency natively.
    Plan { method: "getDdrResidency", op: Op::ReadString, nodes: &["/sys/power/ddr/residency", "/sys/power/rpmh_stats/master_stats"] },
    // SM7325 UFS controller: 1d84000.ufshc
    Plan { method: "getDevinfoUfsInfo", op: Op::ReadString, nodes: &["/proc/devinfo/ufs", "/sys/devices/platform/soc/1d84000.ufshc/string_descriptors/product_name"] },
    // Donor reads /proc/devinfo/ddr only (do not return /sys/power/ddr/residency frequency stats).
    Plan { method: "getDevinfoDDRInfo", op: Op::ReadString, nodes: &["/proc/devinfo/ddr"] },
    Plan { method: "getDevinfoUfsVersionInfo", op: Op::ReadString, nodes: &["/proc/devinfo/ufs_version", "/sys/devices/platform/soc/1d84000.ufshc/device_descriptor/specification_version"] },
    Plan { method: "getExt4FragScore", op: Op::ReadString, nodes: &["/proc/fs/ext4/%s/mb_groups", "/proc/fs/ext4/%s/mb_stats"] },
    Plan { method: "getExt4FreefragInfo", op: Op::ReadString, nodes: &["/proc/fs/ext4/%s/mb_stats", "/proc/fs/ext4/%s/mb_groups"] },
    Plan { method: "getF2fsMovedBlks", op: Op::Special, nodes: &["/sys/fs/f2fs/"] },
    Plan { method: "getHIAllocWait", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/alloc_wait", "/proc/pressure/memory"] },
    Plan { method: "getHICpuInfo", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/cpu_info", "/proc/loadavg"] },
    Plan { method: "getHICpuLoading", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/cpu_loading", "/proc/loadavg"] },
    Plan { method: "getHIDState", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/dstate", "/proc/pressure/cpu"] },
    Plan { method: "getHIEmcdrvIowait", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/emcdrv_iowait", "/proc/pressure/io"] },
    Plan { method: "getHIFsyncWait", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/fsync_wait", "/proc/pressure/io"] },
    Plan { method: "getHIIonWait", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/ion_wait", "/proc/pressure/memory"] },
    Plan { method: "getHIIowait", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/iowait", "/proc/pressure/io"] },
    Plan { method: "getHIIowaitHung", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/iowait_hung", "/proc/pressure/io"] },
    Plan { method: "getHIKswapdLoading", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/kswapd_loading", "/proc/vmstat"] },
    Plan { method: "getHISchedLatency", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/sched_latency", "/proc/schedstat"] },
    Plan { method: "getHIScmCall", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/scm_call", "/proc/sched_debug"] },
    Plan { method: "getHIUfsFeature", op: Op::ReadStruct, nodes: &["/proc/oplus_healthinfo/ufs_feature", "/sys/devices/platform/soc/1d84000.ufshc/health_descriptor/life_time_estimation_a"] },
    Plan { method: "getKernelVersion", op: Op::Special, nodes: &["/proc/version"] },
    Plan { method: "getKmallocDebug", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/kmalloc_debug", "/proc/oplus_mem/memleak_detect/kmalloc_debug", "/proc/slabinfo"] },
    Plan { method: "getKmallocOrigin", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/kmalloc_origin", "/proc/oplus_mem/memleak_detect/kmalloc_origin", "/proc/slabinfo"] },
    Plan { method: "getKmallocUsed", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/kmalloc_used", "/proc/oplus_mem/memleak_detect/kmalloc_used", "/proc/slabinfo"] },
    Plan { method: "getMemMonitor", op: Op::ReadString, nodes: &["/proc/oplus_mem/memory_monitor", "/proc/memory_monitor", "/proc/meminfo"] },
    Plan { method: "getOswapVersion", op: Op::Constant, nodes: &[] },
    Plan { method: "getUfsSignalRecordUpload", op: Op::ReadString, nodes: &["/proc/ufs_signalShow/record_upload"] },
    Plan { method: "getUfsplusHpbStatus", op: Op::ReadIntScan, nodes: &["/proc/devinfo/ufsplus_status"] },
    Plan { method: "getUfsplusTwStatus", op: Op::ReadIntScan, nodes: &["/proc/devinfo/ufsplus_status"] },
    Plan { method: "getVmallocDebug", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/vmalloc_debug", "/proc/vmallocinfo"] },
    Plan { method: "getVmallocHashCal", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/vmalloc_hash_cal", "/proc/oplus_mem/memleak_detect/vmalloc_hash_cal", "/proc/vmallocinfo"] },
    Plan { method: "getVmallocUsed", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/vmalloc_used", "/proc/oplus_mem/memleak_detect/vmalloc_used", "/proc/vmallocinfo"] },
    Plan { method: "getallocwait", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/alloc_wait", "/proc/pressure/memory"] },
    Plan { method: "getdstate", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/dstate", "/proc/pressure/cpu"] },
    Plan { method: "getfsyncwait", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/fsync_wait", "/proc/pressure/io"] },
    Plan { method: "getionwait", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/ion_wait", "/proc/pressure/memory"] },
    Plan { method: "getiowait", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/iowait", "/proc/pressure/io"] },
    Plan { method: "getschedlatency", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/sched_latency", "/proc/schedstat"] },
    Plan { method: "hybridswap_memcg_para_read", op: Op::ReadString, nodes: &["/dev/memcg/memory.usage_in_bytes"] },
    // Never read /dev/memcg/apps/memory.swappiness (returns 60 on A52s) as write return status.
    Plan { method: "hybridswap_memcg_para_write", op: Op::Constant, nodes: &[] },
    Plan { method: "hybridswap_zram_para_read", op: Op::ReadString, nodes: &["/sys/block/zram0/hybridswap_enable", "/sys/block/zram0/mm_stat"] },
    Plan { method: "hybridswap_zram_para_write", op: Op::ReadInt, nodes: &["/sys/block/zram0/hybridswap_enable"] },
    Plan { method: "isJankTaskTrackEnable", op: Op::Special, nodes: &["/proc/jank_info/cpu_jank_info/task_track_enable"] },
    Plan { method: "perProcessMemReadahead", op: Op::ReadInt, nodes: &["/proc/process_reclaim"] },
    Plan { method: "perProcessMemReclaim", op: Op::ReadInt, nodes: &["/proc/process_reclaim"] },
    Plan { method: "readCallStack", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/callstack", "/proc/self/stack"] },
    Plan { method: "readClmEnable", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/clm_enable"] },
    Plan { method: "readClmHighLoadAll", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/clm_highload_all"] },
    Plan { method: "readClmHighLoadGrp", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/clm_highload_grp"] },
    Plan { method: "readClmLowLoadGrp", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/clm_lowload_grp"] },
    Plan { method: "readCpuTaskstats", op: Op::ReadString, nodes: &["/proc/task_cpustats", "/proc/uid_cputime/show_uid_stat"] },
    Plan { method: "readDBacktrace", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/d_backtrace", "/proc/self/stack"] },
    Plan { method: "readDConvert", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/d_convert", "/proc/sched_debug"] },
    Plan { method: "readFgFreqsThreshold", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/fg_freqs_threshold", "/sys/devices/system/cpu/cpufreq/policy0/scaling_min_freq"] },
    Plan { method: "readIOBacktrace", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/io_backtrace", "/proc/self/stack"] },
    Plan { method: "readIomonitorInfo", op: Op::ReadString, nodes: &["/proc/IoMonitor/uid_io_show", "/proc/uid_io/stats"] },
    Plan { method: "readJankCpuIndicator", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/load_indicator", "/proc/loadavg"] },
    Plan { method: "readJankCpuInfo", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/cpu_info", "/proc/cpuinfo"] },
    Plan { method: "readJankCpuInfoSig", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/cpu_info_sig", "/proc/cpuinfo"] },
    Plan { method: "readJankCpuLoad", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/cpu_load", "/proc/loadavg"] },
    Plan { method: "readJankCpuLoad32", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/cpu_load32", "/proc/loadavg"] },
    Plan { method: "readJankCpuLoad32Scale", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/cpu_load32_scale", "/proc/loadavg"] },
    Plan { method: "readJankTaskTrack", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/task_track"] },
    Plan { method: "readJankTaskTrackByPid", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/task_track"] },
    Plan { method: "readJankVersion", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/version", "/proc/version"] },
    Plan { method: "readKmallocDebugCreate", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/kmalloc_debug_create", "/proc/oplus_mem/memleak_detect/kmalloc_debug_create", "/proc/slabinfo"] },
    Plan { method: "readLimitTable", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/limit_table", "/proc/sched_debug"] },
    Plan { method: "readMemleakDetectThread", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/memleak_detect_thread", "/proc/oplus_mem/memleak_detect/memleak_detect_thread"] },
    Plan { method: "readMemoryByPids", op: Op::Special, nodes: &[] },
    Plan { method: "readMemoryByUids", op: Op::Special, nodes: &[] },
    Plan { method: "readNandswapProc", op: Op::ReadString, nodes: &["/proc/nandswap/fn_enable", "/proc/swaps"] },
    Plan { method: "readNormalizeRealTime", op: Op::ReadString, nodes: &["/proc/task_info/task_load_info/normalize_real_time", "/proc/pressure/cpu"] },
    Plan { method: "readNormalizeRunningTime", op: Op::ReadString, nodes: &["/proc/task_info/task_load_info/normalize_running_time", "/proc/pressure/cpu"] },
    Plan { method: "readOplusReserve3", op: Op::ReadString, nodes: &["/dev/block/by-name/oplusreserve3"] },
    Plan { method: "readOsvelteVersion", op: Op::Special, nodes: &["/dev/osvelte"] },
    Plan { method: "readPidsSet", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/pids_set"] },
    Plan { method: "readRealTime", op: Op::ReadString, nodes: &["/proc/task_info/task_load_info/real_time", "/proc/uptime"] },
    Plan { method: "readRunningTime", op: Op::ReadString, nodes: &["/proc/task_info/task_load_info/running_time", "/proc/uptime"] },
    Plan { method: "readSchedInfoThreshold", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/sched_info_threshold", "/proc/sched_debug"] },
    // Adreno 642L GPU (/sys/class/kgsl/kgsl-3d0/)
    Plan { method: "readSgeFreqInfo", op: Op::ReadString, nodes: &["/proc/sgefreqinfo", "/proc/task_info/task_cpustats/sgefreqinfo", "/sys/class/kgsl/kgsl-3d0/gpuclk", "/sys/class/kgsl/kgsl-3d0/devfreq/cur_freq"] },
    Plan { method: "readSgeInfo", op: Op::ReadString, nodes: &["/proc/sgeinfo", "/proc/task_info/task_cpustats/sgeinfo", "/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage"] },
    // Dynamic userdata F2FS resolution (via /dev/block/by-name/userdata + /sys/fs/f2fs scan)
    Plan { method: "readStorageFeature", op: Op::Special, nodes: &["/sys/fs/f2fs/"] },
    Plan { method: "readTargetProcess", op: Op::ReadString, nodes: &["/proc/task_info/task_load_info/target_process", "/proc/self/comm"] },
    Plan { method: "readTaskCpustatsEnable", op: Op::ReadString, nodes: &["/proc/task_info/task_cpustats/task_cpustats_enable"] },
    Plan { method: "readTaskSchedInfo", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/version", "/proc/sched_debug"] },
    Plan { method: "readTidsSet", op: Op::ReadString, nodes: &["/proc/task_info/task_sched_info/tids_set"] },
    Plan { method: "readUxTaskTrack", op: Op::ReadString, nodes: &["/proc/oplus_scheduler/sched_assist/ux_task"] },
    Plan { method: "readVaFeature", op: Op::ReadString, nodes: &["/proc/oplus_healthinfo/va_feature", "/proc/oplus_mem/memleak_detect/va_feature", "/proc/self/maps"] },
    Plan { method: "readVersion", op: Op::ReadString, nodes: &["/proc/version"] },
    Plan { method: "removeTaskTrackPid", op: Op::WriteInt, nodes: &["/proc/jank_info/cpu_jank_info/task_track"] },
    Plan { method: "searchAcmNomediaDirName", op: Op::Constant, nodes: &[] },
    Plan { method: "setAcmOpstat", op: Op::Constant, nodes: &[] },
    Plan { method: "setDamonReclaimColdTime", op: Op::ReadInt, nodes: &["/sys/module/damon_reclaim/parameters/min_age"] },
    Plan { method: "setDamonReclaimMonitoring", op: Op::ReadInt, nodes: &["/sys/module/damon_reclaim/parameters/sample_interval"] },
    Plan { method: "setDamonReclaimQuota", op: Op::ReadInt, nodes: &["/sys/module/damon_reclaim/parameters/quota_ms"] },
    Plan { method: "setDamonReclaimWmarks", op: Op::ReadInt, nodes: &["/sys/module/damon_reclaim/parameters/wmarks_low"] },
    Plan { method: "setFgUids", op: Op::Write, nodes: &["/proc/fg_info/fg_uids"] },
    Plan { method: "setFrameRate", op: Op::Write, nodes: &["/proc/sys/walt/frame_rate", "/proc/sys/kernel/frame_rate"] },
    Plan { method: "setImFlag", op: Op::Write, nodes: &["/proc/oplus_scheduler/sched_assist/im_flag"] },
    Plan { method: "setProcessReclaim", op: Op::ReadInt, nodes: &["/proc/process_reclaim"] },
    Plan { method: "setSchedAssistImptTask", op: Op::Write, nodes: &["/proc/oplus_scheduler/sched_assist/sched_impt_task", "/proc/sys/kernel/sched_impt_tgid"] },
    Plan { method: "setSchedAssistScene", op: Op::Write, nodes: &["/proc/oplus_scheduler/sched_assist/sched_assist_scene", "/proc/sys/kernel/sched_assist_scene"] },
    Plan { method: "setSlideboost", op: Op::Write, nodes: &["/proc/sys/walt/slide_boost_enabled", "/proc/sys/kernel/slide_boost_enabled"] },
    Plan { method: "setTpdID", op: Op::ReadInt, nodes: &["/sys/module/tpd/parameters/tpd_id"] },
    Plan { method: "setTpdSerialParams", op: Op::ReadInt, nodes: &["/sys/module/tpd/parameters/tpd_cmds"] },
    Plan { method: "writeClmEnable", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/clm_enable"] },
    Plan { method: "writeClmHighLoadAll", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/clm_highload_all"] },
    Plan { method: "writeClmHighLoadGrp", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/clm_highload_grp"] },
    Plan { method: "writeClmLowLoadGrp", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/clm_lowload_grp"] },
    Plan { method: "writeDBacktrace", op: Op::Constant, nodes: &[] },
    // NEVER fall back to cpufreq policy0/scaling_min_freq on writes.
    Plan { method: "writeFgFreqsThreshold", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/fg_freqs_threshold"] },
    Plan { method: "writeIOBacktrace", op: Op::Write, nodes: &["/proc/task_info/task_sched_info/io_backtrace"] },
    Plan { method: "writeJankTaskTrackEnable", op: Op::WriteInt, nodes: &["/proc/jank_info/cpu_jank_info/task_track_enable"] },
    Plan { method: "writeKmallocDebugCreate", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/kmalloc_debug_create", "/proc/oplus_mem/memleak_detect/kmalloc_debug_create"] },
    Plan { method: "writeKmallocDebugCreateWithType", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/kmalloc_debug_create", "/proc/oplus_mem/memleak_detect/kmalloc_debug_create"] },
    Plan { method: "writeMemMonitor", op: Op::ReadInt, nodes: &["/proc/memory_monitor", "/proc/oplus_mem/memory_monitor"] },
    Plan { method: "writeMemleakDetectThread", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/memleak_detect_thread", "/proc/oplus_mem/memleak_detect/memleak_detect_thread"] },
    Plan { method: "writeMonitorStatus", op: Op::Constant, nodes: &[] },
    Plan { method: "writeNandswapProc", op: Op::ReadInt, nodes: &["/proc/nandswap/fn_enable"] },
    Plan { method: "writeOplusReserve3", op: Op::ReadInt, nodes: &["/dev/block/by-name/oplusreserve3"] },
    Plan { method: "writePidsSet", op: Op::Write, nodes: &["/proc/task_info/task_sched_info/pids_set"] },
    Plan { method: "writeSchedInfoThreshold", op: Op::Write, nodes: &["/proc/task_info/task_sched_info/sched_info_threshold"] },
    Plan { method: "writeStorageFeature", op: Op::Constant, nodes: &[] },
    Plan { method: "writeTaskSchedInfo", op: Op::Write, nodes: &["/proc/task_info/task_sched_info/task_sched_info_enable"] },
    Plan { method: "writeTidsSet", op: Op::Write, nodes: &["/proc/task_info/task_sched_info/tids_set"] },
    Plan { method: "writeUxState", op: Op::ReadInt, nodes: &["/proc/oplus_scheduler/sched_assist/ux_task"] },
    Plan { method: "writeVaFeature", op: Op::ReadInt, nodes: &["/proc/oplus_healthinfo/va_feature", "/proc/oplus_mem/memleak_detect/va_feature"] },
    // Validated SM7325 cpufreq governor setter (policy0/4/7 + available governor check)
    Plan { method: "setFreqGoverner", op: Op::Special, nodes: &["/sys/devices/system/cpu/cpufreq/policy"] },
    Plan { method: "enableAudioPerf", op: Op::ReadInt, nodes: &["/proc/oplus_scheduler/sched_assist/audio/enable"] },
    Plan { method: "writeTmemoryMemory", op: Op::ReadInt, nodes: &["/sys/tmemory/"] },
    Plan { method: "writeTmemorySwitch", op: Op::ReadInt, nodes: &["/sys/tmemory/"] },
    Plan { method: "writeTmemoryFlushBusy", op: Op::ReadInt, nodes: &["/sys/tmemory/"] },
    Plan { method: "writeTmemoryFlushIdle", op: Op::ReadInt, nodes: &["/sys/tmemory/"] },
    Plan { method: "writeTmemoryCapacity", op: Op::ReadInt, nodes: &["/sys/tmemory/"] },
    Plan { method: "writeTmemoryHighWaterRatio", op: Op::ReadInt, nodes: &["/sys/tmemory/"] },
    Plan { method: "readTmemorySysdirtypages", op: Op::ReadString, nodes: &["/sys/tmemory/"] },
    Plan { method: "readTmemoryDirtypages", op: Op::ReadString, nodes: &["/sys/tmemory/"] },
    Plan { method: "readTmemoryErrorStat", op: Op::ReadString, nodes: &["/sys/tmemory/"] },
    Plan { method: "readTmemoryIoLatency", op: Op::ReadString, nodes: &["/sys/tmemory/"] },
    Plan { method: "getClmThreshold", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/clm_report_threshold"] },
    Plan { method: "getClmMuxSwitch", op: Op::ReadString, nodes: &["/proc/jank_info/cpu_jank_info/clm_mux_switch"] },
    Plan { method: "setClmThreshold", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/clm_report_threshold"] },
    Plan { method: "setClmMuxSwitch", op: Op::Write, nodes: &["/proc/jank_info/cpu_jank_info/clm_mux_switch"] },
];

/// Transaction code -> plan. Codes are 1-based; code 0 is the "no such method"
/// slot AIDL never uses.
pub fn plan_for(code: u32) -> Option<&'static Plan> {
    if code == 0 {
        return None;
    }
    NODE_TABLE.get((code - 1) as usize)
}

/// Substitute the method's string argument into a `%s` template.
pub fn subst(template: &str, arg: &str) -> String {
    match template.find("%s") {
        Some(pos) => {
            let mut out = String::with_capacity(template.len() + arg.len());
            out.push_str(&template[..pos]);
            out.push_str(arg);
            out.push_str(&template[pos + 2..]);
            out
        }
        None => template.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_has_one_plan_per_v1_base_method() {
        assert_eq!(NODE_TABLE.len(), 169);
    }

    #[test]
    fn every_code_resolves_and_out_of_range_does_not() {
        for code in 1..=169u32 {
            assert!(plan_for(code).is_some(), "code {} missing", code);
            assert_eq!(
                plan_for(code).unwrap().method,
                NODE_TABLE[code as usize - 1].method
            );
        }
        assert!(plan_for(0).is_none());
        assert!(plan_for(170).is_none());
    }

    #[test]
    fn spot_check_the_declaration_order() {
        assert_eq!(NODE_TABLE[0].method, "addAcmDirName");
        assert_eq!(NODE_TABLE[3].method, "addTaskTrackPid");
        assert_eq!(NODE_TABLE[94].method, "readMemoryByPids");
        assert_eq!(NODE_TABLE[114].method, "readVersion");
        assert_eq!(NODE_TABLE[168].method, "setClmMuxSwitch");
    }

    #[test]
    fn table_matches_the_v5_aidl_declaration_order_exactly() {
        let aidl = include_str!("../../aidl/vendor/oplus/hardware/performance/IPerformance.aidl");
        let mut declared = Vec::new();
        for line in aidl.lines() {
            let trimmed = line.trim_start();
            let name = [
                "int ",
                "void ",
                "String ",
                "long ",
                "boolean ",
                "ProcReqHal ",
                "ProcMemStatRet ",
                "OsvelteVersionRet ",
                "TaskWakeInfo ",
            ]
            .iter()
            .find_map(|prefix| trimmed.strip_prefix(prefix))
            .and_then(|rest| rest.split('(').next());
            if let Some(name) = name {
                if name.chars().next().map_or(false, |c| c.is_ascii_lowercase()) {
                    declared.push(name.to_string());
                }
            }
        }
        assert_eq!(declared.len(), 175, "the V5 AIDL parse drifted");
        for (index, name) in declared[..169].iter().enumerate() {
            assert_eq!(
                NODE_TABLE[index].method, *name,
                "index {} (code {}): table says {}, AIDL says {}",
                index,
                index + 1,
                NODE_TABLE[index].method,
                name
            );
        }
        assert_eq!(
            &declared[169..175],
            &[
                "setWakeSeedThread",
                "getWakeThreadsAffinityOrdered",
                "setExtSchedProp",
                "readMMParameters",
                "writeMMParameters",
                "writeHoraeQmi",
            ]
        );
    }

    #[test]
    fn no_mtk_or_transsion_or_unsafe_write_nodes_remain() {
        const FORBIDDEN: &[&str] = &[
            "trans_sched",
            "trans_scheduler",
            "/proc/cpu_loading",
            "13000000.mali",
            "/sys/kernel/ged",
            "gpufreqv2",
            "mtk_mali",
            "ufs_debug",
            "spower_test",
            "tp_report_rate_switch",
            "/proc/game_mode",
            "/proc/game_state",
            "dm-11",
            "dm-39",
            "uid_procstat/set",
        ];
        for plan in NODE_TABLE {
            for node in plan.nodes {
                for bad in FORBIDDEN {
                    assert!(
                        !node.contains(bad),
                        "{} still references forbidden node {} (matched {})",
                        plan.method,
                        node,
                        bad
                    );
                }
            }
            if matches!(plan.op, Op::Write | Op::WriteInt) {
                for node in plan.nodes {
                    assert!(
                        !node.contains("scaling_min_freq") && !node.contains("scaling_max_freq"),
                        "{} must not blindly write cpufreq node {}",
                        plan.method,
                        node
                    );
                }
            }
        }
    }

    #[test]
    fn subst_replaces_only_the_first_placeholder() {
        assert_eq!(
            subst("/proc/fs/ext4/%s/mb_groups", "sda34"),
            "/proc/fs/ext4/sda34/mb_groups"
        );
        assert_eq!(subst("/proc/version", "x"), "/proc/version");
        assert_eq!(subst("a%s%s", "b"), "ab%s");
    }

    #[test]
    fn every_string_op_that_reads_has_at_least_one_node() {
        for plan in NODE_TABLE {
            let needs_nodes = !matches!(plan.op, Op::Constant | Op::Special);
            if needs_nodes {
                assert!(!plan.nodes.is_empty(), "{} has no candidates", plan.method);
            }
        }
    }
}
