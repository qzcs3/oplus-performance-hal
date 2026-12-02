// ColorOS 17 V5 (175-method) Performance HAL implementation for
// Samsung Galaxy A52s 5G (SM7325 / Adreno 642L / 5.4.302-NovaKernel).
//
// Synchronized 1:1 with rust/src/nodes.rs, rust/src/core.rs, and rust/src/perf_v4.rs.
// - ZERO MediaTek, Transsion, or SD8-Elite paths.
// - Verified SM7325 DDR (/sys/power/ddr/residency), UFS (1d84000.ufshc),
//   Adreno 642L KGSL (/sys/class/kgsl/kgsl-3d0/), F2FS moved blocks,
//   validated cpufreq governor writes (policy0/4/7 + available governors),
//   and ColorOS 17 V5 contract (writeHoraeQmi, readMMParameters "-ERROR",
//   writeMMParameters 1..=1000, setExtSchedProp always STATUS_OK).
#include "PerfHal.h"
#include "debug_log.h"

#include <android/log.h>
#include <aidl/vendor/oplus/hardware/performance/MmWatermarkScale.h>
#include <aidl/vendor/oplus/hardware/performance/OsvelteVersionRet.h>
#include <aidl/vendor/oplus/hardware/performance/ProcMemStat.h>
#include <aidl/vendor/oplus/hardware/performance/ProcMemStatRet.h>
#include <aidl/vendor/oplus/hardware/performance/ProcReqHal.h>
#include <aidl/vendor/oplus/hardware/performance/TaskWakeInfo.h>
#include <aidl/vendor/oplus/hardware/performance/ThreadInfo.h>

#include <algorithm>
#include <cerrno>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <dirent.h>
#include <fcntl.h>
#include <limits.h>
#include <sstream>
#include <string>
#include <sys/stat.h>
#include <unistd.h>
#include <vector>

namespace {

using ::aidl::vendor::oplus::hardware::performance::MmWatermarkScale;
using ::aidl::vendor::oplus::hardware::performance::OsvelteVersionRet;
using ::aidl::vendor::oplus::hardware::performance::ProcMemStat;
using ::aidl::vendor::oplus::hardware::performance::ProcMemStatRet;
using ::aidl::vendor::oplus::hardware::performance::ProcReqHal;
using ::aidl::vendor::oplus::hardware::performance::TaskWakeInfo;
using ::aidl::vendor::oplus::hardware::performance::ThreadInfo;

constexpr size_t kMaxRead = 256 * 1024;
constexpr size_t kMaxProcEnum = 400;  // Matches donor readMemoryByPids/Uids cap (0x190).
constexpr int32_t kWakeRetOk = 1;
constexpr int32_t kWakeRetErr = -1;
constexpr int32_t kMmEinval = -22;
constexpr int32_t kMmWatermarkMin = 1;
constexpr int32_t kMmWatermarkMax = 1000;
constexpr int32_t kHoraeOpenErr = -2;
constexpr int32_t kErrNoEnt = -2;
constexpr int32_t kErrInval = -22;

constexpr const char* kNodeRtInfo = "/proc/waker_identify/rt_info";
constexpr const char* kNodeWakerInfo = "/proc/waker_identify/waker_info";
constexpr const char* kNodeSchedProp = "/proc/oplus_scheduler/sched_assist/sched_prop";
constexpr const char* kNodeWatermark = "/proc/sys/vm/watermark_scale_factor";
constexpr const char* kNodeHoraeQmi = "/proc/horae_qmi";

std::string read_file(const char* path) {
    int fd = ::open(path, O_RDONLY | O_CLOEXEC);
    if (fd < 0) return {};
    std::string out;
    char buf[4096];
    ssize_t n;
    while (out.size() < kMaxRead &&
           (n = ::read(fd, buf, std::min(sizeof(buf), kMaxRead - out.size()))) > 0) {
        out.append(buf, static_cast<size_t>(n));
    }
    ::close(fd);
    return out;
}

bool write_file(const char* path, const char* val) {
    int fd = ::open(path, O_WRONLY | O_CLOEXEC);
    if (fd < 0) return false;
    ssize_t r = ::write(fd, val, ::strlen(val));
    ::close(fd);
    return r >= 0;
}

int write_file_errno(const char* path, const std::string& val, ssize_t* written_out = nullptr) {
    int fd = ::open(path, O_WRONLY | O_CLOEXEC);
    if (fd < 0) return -errno;
    ssize_t r = ::write(fd, val.data(), val.size());
    int saved = (r < 0) ? errno : 0;
    ::close(fd);
    if (r < 0) return -(saved ? saved : 1);
    if (written_out) *written_out = r;
    return 0;
}

std::string read_first(const char* const* cands) {
    for (int i = 0; cands[i] != nullptr; ++i) {
        std::string s = read_file(cands[i]);
        if (!s.empty()) return s;
    }
    return {};
}

int32_t parse_leading_int(const std::string& text) {
    const char* p = text.c_str();
    while (*p == ' ' || *p == '\t' || *p == '\n' || *p == '\r') ++p;
    char* end = nullptr;
    long v = ::strtol(p, &end, 10);
    if (end == p) return 0;
    if (v > INT32_MAX) return INT32_MAX;
    if (v < INT32_MIN) return INT32_MIN;
    return static_cast<int32_t>(v);
}

int32_t read_int_first(const char* const* cands) {
    for (int i = 0; cands[i] != nullptr; ++i) {
        std::string s = read_file(cands[i]);
        if (s.empty()) continue;
        return parse_leading_int(s);
    }
    return 0;
}

int32_t read_int_scan_first(const char* const* cands) {
    for (int i = 0; cands[i] != nullptr; ++i) {
        std::string s = read_file(cands[i]);
        if (s.empty()) continue;
        for (size_t p = 0; p < s.size(); ++p) {
            if (s[p] < '0' || s[p] > '9') continue;
            return parse_leading_int(s.substr(p));
        }
    }
    return 0;
}

bool path_exists_first(const char* const* cands) {
    for (int i = 0; cands[i] != nullptr; ++i) {
        struct stat st {};
        if (::stat(cands[i], &st) == 0) return true;
    }
    return false;
}

bool write_first(const char* const* cands, const std::string& val) {
    for (int i = 0; cands[i] != nullptr; ++i) {
        if (write_file(cands[i], val.c_str())) return true;
    }
    return false;
}

bool write_int_first(const char* const* cands, int32_t val) {
    char b[24];
    ::snprintf(b, sizeof(b), "%d", val);
    return write_first(cands, b);
}

bool is_safe_path_component(const std::string& arg) {
    if (arg.empty() || arg == "." || arg == "..") return false;
    for (char c : arg) {
        if (c == '/' || c == '\0') return false;
    }
    if (arg.find("..") != std::string::npos) return false;
    return true;
}

std::string subst_first(const char* tmpl, const std::string& arg) {
    std::string t(tmpl);
    size_t p = t.find("%s");
    if (p != std::string::npos) t.replace(p, 2, arg);
    return t;
}

std::string read_first_sub(const char* const* cands, const std::string& arg) {
    if (!is_safe_path_component(arg)) return {};
    for (int i = 0; cands[i] != nullptr; ++i) {
        std::string s = read_file(subst_first(cands[i], arg).c_str());
        if (!s.empty()) return s;
    }
    return {};
}

int32_t read_kernel_version() {
    std::string s = read_file("/proc/version");
    const char* v = ::strstr(s.c_str(), "version");
    if (!v) return 0;
    v += 7;
    while (*v == ' ') ++v;
    int major = 0, minor = 0;
    if (::sscanf(v, "%d.%d", &major, &minor) != 2) return 0;
    return major * 100 + minor;
}

std::string trim_trailing_newlines(std::string s) {
    while (!s.empty() && (s.back() == '\n' || s.back() == '\r')) s.pop_back();
    return s;
}

std::string trim_ws(const std::string& s) {
    size_t a = 0;
    while (a < s.size() && (s[a] == ' ' || s[a] == '\t' || s[a] == '\n' || s[a] == '\r')) ++a;
    size_t b = s.size();
    while (b > a && (s[b - 1] == ' ' || s[b - 1] == '\t' || s[b - 1] == '\n' || s[b - 1] == '\r')) --b;
    return s.substr(a, b - a);
}

std::string resolve_userdata_f2fs_dev() {
    char linkbuf[PATH_MAX];
    ssize_t n = ::readlink("/dev/block/by-name/userdata", linkbuf, sizeof(linkbuf) - 1);
    if (n > 0) {
        linkbuf[n] = '\0';
        const char* slash = ::strrchr(linkbuf, '/');
        std::string dev = slash ? (slash + 1) : linkbuf;
        if (!dev.empty()) return dev;
    }
    return {};
}

std::string read_storage_feature_f2fs() {
    std::string dev = resolve_userdata_f2fs_dev();
    if (!dev.empty()) {
        std::string s = read_file(("/sys/fs/f2fs/" + dev + "/sec_fs_stat").c_str());
        if (!s.empty()) return s;
        s = read_file(("/sys/fs/f2fs/" + dev + "/features").c_str());
        if (!s.empty()) return s;
    }
    DIR* d = ::opendir("/sys/fs/f2fs");
    if (!d) return {};
    std::string out;
    while (struct dirent* e = ::readdir(d)) {
        if (e->d_name[0] == '.' || ::strncmp(e->d_name, "loop", 4) == 0) continue;
        out = read_file((std::string("/sys/fs/f2fs/") + e->d_name + "/sec_fs_stat").c_str());
        if (!out.empty()) break;
        out = read_file((std::string("/sys/fs/f2fs/") + e->d_name + "/features").c_str());
        if (!out.empty()) break;
    }
    ::closedir(d);
    return out;
}

bool read_f2fs_pair(const std::string& dev, int64_t* total_out) {
    std::string fg = read_file(("/sys/fs/f2fs/" + dev + "/moved_blocks_foreground").c_str());
    std::string bg = read_file(("/sys/fs/f2fs/" + dev + "/moved_blocks_background").c_str());
    if (fg.empty() && bg.empty()) return false;
    int64_t fg_v = std::max<int32_t>(0, parse_leading_int(fg));
    int64_t bg_v = std::max<int32_t>(0, parse_leading_int(bg));
    *total_out = fg_v + bg_v;
    return true;
}

std::string f2fs_moved_blocks() {
    std::string dev = resolve_userdata_f2fs_dev();
    if (!dev.empty()) {
        int64_t total = 0;
        if (read_f2fs_pair(dev, &total)) {
            return std::to_string(total);
        }
    }
    DIR* d = ::opendir("/sys/fs/f2fs");
    if (!d) return {};
    bool found = false;
    int64_t best = 0;
    while (struct dirent* e = ::readdir(d)) {
        if (e->d_name[0] == '.' || ::strncmp(e->d_name, "loop", 4) == 0) continue;
        int64_t total = 0;
        if (read_f2fs_pair(e->d_name, &total)) {
            if (!found || total > best) {
                best = total;
                found = true;
            }
        }
    }
    ::closedir(d);
    return found ? std::to_string(best) : std::string();
}

bool is_valid_a52s_policy(int32_t policy) {
    return policy == 0 || policy == 4 || policy == 7;
}

int32_t set_freq_governor_a52s(const std::string& raw_gov, const std::vector<int32_t>& policies) {
    // Verified against donor Performance::setFreqGoverner (0x27b30..0x27dfc):
    //   - negative policy entries are skipped
    //   - invalid/unsupported policy or governor returns -ENOENT / -EINVAL
    //   - open/write failure returns -errno immediately
    //   - empty list or all writes succeeding returns 0
    if (policies.empty()) return 0;
    std::string gov = trim_ws(raw_gov);
    if (gov.empty()) return kErrInval;
    for (char c : gov) {
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r') return kErrInval;
    }
    for (int32_t policy : policies) {
        if (policy < 0) continue;
        if (!is_valid_a52s_policy(policy)) return kErrNoEnt;
        std::string base = "/sys/devices/system/cpu/cpufreq/policy" + std::to_string(policy);
        std::string avail = read_file((base + "/scaling_available_governors").c_str());
        if (avail.empty()) return kErrNoEnt;
        std::istringstream iss(avail);
        std::string tok;
        bool allowed = false;
        while (iss >> tok) {
            if (tok == gov) {
                allowed = true;
                break;
            }
        }
        if (!allowed) return kErrInval;
        int rc = write_file_errno((base + "/scaling_governor").c_str(), gov);
        if (rc < 0) return rc;
    }
    return 0;
}

bool parse_strict_int32(const std::string& raw, int32_t* out) {
    std::string s = trim_ws(raw);
    if (s.empty()) return false;
    const char* p = s.c_str();
    char* end = nullptr;
    errno = 0;
    long v = ::strtol(p, &end, 10);
    if (end == p || *end != '\0' || errno == ERANGE) return false;
    if (v > INT32_MAX || v < INT32_MIN) return false;
    *out = static_cast<int32_t>(v);
    return true;
}

int32_t count_proc_fds(const std::string& pdir) {
    DIR* d = ::opendir((pdir + "/fd").c_str());
    if (!d) return 0;
    int32_t count = 0;
    while (struct dirent* e = ::readdir(d)) {
        if (e->d_name[0] == '.') continue;
        ++count;
    }
    ::closedir(d);
    return count;
}

bool is_numeric_name(const char* name) {
    if (!name || *name == '\0') return false;
    for (const char* p = name; *p; ++p) {
        if (*p < '0' || *p > '9') return false;
    }
    return true;
}

int64_t sum_smaps_field(const std::string& text, const char* key, bool* found_out = nullptr) {
    const size_t klen = ::strlen(key);
    int64_t total = 0;
    bool found = false;
    size_t pos = 0;
    while (pos < text.size()) {
        size_t eol = text.find('\n', pos);
        if (eol == std::string::npos) eol = text.size();
        if (text.compare(pos, klen, key) == 0) {
            const char* p = text.c_str() + pos + klen;
            while (*p == ' ' || *p == '\t') ++p;
            char* end = nullptr;
            long long v = ::strtoll(p, &end, 10);
            if (end != p) {
                total += v;
                found = true;
            }
        }
        pos = eol + 1;
    }
    if (found_out) *found_out = found;
    return total;
}

bool parse_status_int(const std::string& status, const char* prefix, int32_t* out) {
    const size_t plen = ::strlen(prefix);
    size_t pos = 0;
    while (pos < status.size()) {
        size_t eol = status.find('\n', pos);
        if (eol == std::string::npos) eol = status.size();
        if (status.compare(pos, plen, prefix) == 0) {
            const char* p = status.c_str() + pos + plen;
            while (*p == ' ' || *p == '\t') ++p;
            char* end = nullptr;
            long v = ::strtol(p, &end, 10);
            if (end != p) {
                *out = static_cast<int32_t>(v);
                return true;
            }
        }
        pos = eol + 1;
    }
    return false;
}

int64_t page_kib() {
    long ps = ::sysconf(_SC_PAGESIZE);
    return (ps > 0) ? (ps / 1024) : 4;
}

ProcMemStat build_stat_from_smaps(int32_t pid, const std::string& comm, char16_t oom_adj,
                                  int32_t uid, int32_t ppid, int32_t vss, int32_t nr_fds,
                                  const std::string& dump) {
    ProcMemStat st {};
    st.comm = comm;
    st.oomScoreAdj = oom_adj;
    st.nrFds = nr_fds;
    st.uid = uid;
    st.pid = pid;
    st.ppid = ppid;
    st.vss = vss;
    st.pss = static_cast<int32_t>(std::max<int64_t>(0, sum_smaps_field(dump, "Pss:")));
    st.swap = static_cast<int32_t>(std::max<int64_t>(0, sum_smaps_field(dump, "Swap:")));
    st.swapRss = static_cast<int32_t>(std::max<int64_t>(0, sum_smaps_field(dump, "SwapPss:")));
    st.anon = static_cast<int32_t>(std::max<int64_t>(0, sum_smaps_field(dump, "Anonymous:")));
    bool has_pss_file = false;
    int64_t file_kb = sum_smaps_field(dump, "Pss_File:", &has_pss_file);
    if (!has_pss_file) file_kb = sum_smaps_field(dump, "FilePmdMapped:");
    st.file = static_cast<int32_t>(std::max<int64_t>(0, file_kb));
    bool has_pss_shmem = false;
    int64_t shmem_kb = sum_smaps_field(dump, "Pss_Shmem:", &has_pss_shmem);
    if (!has_pss_shmem) shmem_kb = sum_smaps_field(dump, "ShmemPmdMapped:");
    st.shmem = static_cast<int32_t>(std::max<int64_t>(0, shmem_kb));
    return st;
}

bool read_proc_mem_stat(int32_t pid, const std::string* preloaded_status, ProcMemStat* out) {
    if (pid <= 0) return false;
    std::string pdir = "/proc/" + std::to_string(pid);
    std::string status_owned;
    const std::string& status = preloaded_status
        ? *preloaded_status
        : (status_owned = read_file((pdir + "/status").c_str()));
    std::string dump = read_file((pdir + "/smaps_rollup").c_str());
    if (dump.empty()) dump = read_file((pdir + "/smaps").c_str());
    std::string comm = trim_trailing_newlines(read_file((pdir + "/comm").c_str()));
    // Donor (0x255f0) stores signed int16_t oom_score_adj (-1000..+1000) in
    // AIDL char (char16_t) via raw 16-bit bit-cast.
    int32_t oom_raw = std::clamp<int32_t>(
        parse_leading_int(read_file((pdir + "/oom_score_adj").c_str())),
        INT16_MIN, INT16_MAX);
    char16_t oom_adj = static_cast<char16_t>(static_cast<int16_t>(oom_raw));
    int32_t uid = 0, ppid = 0, vss = 0;
    parse_status_int(status, "Uid:", &uid);
    parse_status_int(status, "PPid:", &ppid);
    parse_status_int(status, "VmSize:", &vss);
    int32_t nr_fds = count_proc_fds(pdir);
    if (dump.empty()) {
        std::string statm = read_file((pdir + "/statm").c_str());
        if (statm.empty()) return false;
        long long sz = 0, res = 0, sh = 0;
        if (::sscanf(statm.c_str(), "%lld %lld %lld", &sz, &res, &sh) < 3) return false;
        const int64_t pk = page_kib();
        ProcMemStat st {};
        st.comm = std::move(comm);
        st.oomScoreAdj = oom_adj;
        st.nrFds = nr_fds;
        st.uid = uid;
        st.pid = pid;
        st.ppid = ppid;
        st.vss = static_cast<int32_t>(sz * pk);
        st.file = static_cast<int32_t>(sh * pk);
        st.pss = 0;
        *out = std::move(st);
        return true;
    }
    *out = build_stat_from_smaps(pid, comm, oom_adj, uid, ppid, std::max<int32_t>(0, vss), nr_fds, dump);
    return true;
}

void fill_proc_req(const char* const* cands, ProcReqHal* out) {
    out->proc = read_first(cands);
    out->items.clear();
}

}  // namespace

::ndk::ScopedAStatus PerfHal::addAcmDirName(const std::string& in_arg0, int64_t in_arg1, int32_t* _aidl_return) {
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::addAcmNomediaDirName(const std::string& in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::addAcmPkgName(const std::string& in_arg0, int64_t in_arg1, int32_t* _aidl_return) {
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::addTaskTrackPid(int32_t in_arg0, int32_t in_arg1, bool in_arg2, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::clearTaskTrackGroup(int32_t in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track", nullptr};
    write_int_first(c, static_cast<int32_t>(in_arg0));
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::delAcmDirName(const std::string& in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::delAcmNomediaDirName(const std::string& in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::delAcmPkgName(const std::string& in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableDamonReclaim(int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/damon_reclaim/parameters/enabled", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableKmallocDebug(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_debug_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableMultiThreadOptimize(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/sys/kernel/cpu_multi_thread", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableProcessReclaim(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/process_reclaim_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableTaskCpustats(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_cpustats/task_cpustats_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableTaskPlacementDecision(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/task_sched_info_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::disableVmallocDebug(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/vmalloc_debug_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableDamonReclaim(int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/damon_reclaim/parameters/enabled", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableKmallocDebug(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_debug_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableMultiThreadOptimize(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/sys/kernel/cpu_multi_thread", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableProcessReclaim(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/process_reclaim_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableTaskCpustats(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_cpustats/task_cpustats_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableTaskPlacementDecision(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/task_sched_info_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableVmallocDebug(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/vmalloc_debug_enable", nullptr};
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::existMemMonitor(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/memory_monitor", "/proc/oplus_mem/memory_monitor", "/proc/meminfo", nullptr};
    *_aidl_return = path_exists_first(c) ? 1 : 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getAcmDirFlag(const std::string& in_arg0, int64_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getAcmOpstat(int32_t* _aidl_return) {
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getAcmPkgFlag(const std::string& in_arg0, int64_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getDdrResidency(std::string* _aidl_return) {
    static const char* const c[] = {"/sys/power/ddr/residency", "/sys/power/rpmh_stats/master_stats", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getDevinfoUfsInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/devinfo/ufs", "/sys/devices/platform/soc/1d84000.ufshc/string_descriptors/product_name", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getDevinfoDDRInfo(std::string* _aidl_return) {
    // Donor reads /proc/devinfo/ddr only; never fall back to /sys/power/ddr/residency
    // (which is a frequency residency table, not DDR hardware vendor/density info).
    static const char* const c[] = {"/proc/devinfo/ddr", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getDevinfoUfsVersionInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/devinfo/ufs_version", "/sys/devices/platform/soc/1d84000.ufshc/device_descriptor/specification_version", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getExt4FragScore(const std::string& in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/fs/ext4/%s/mb_groups", "/proc/fs/ext4/%s/mb_stats", nullptr};
    *_aidl_return = read_first_sub(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getExt4FreefragInfo(const std::string& in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/fs/ext4/%s/mb_stats", "/proc/fs/ext4/%s/mb_groups", nullptr};
    *_aidl_return = read_first_sub(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getF2fsMovedBlks(std::string* _aidl_return) {
    *_aidl_return = f2fs_moved_blocks();
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIAllocWait(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/alloc_wait", "/proc/pressure/memory", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHICpuInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/cpu_info", "/proc/loadavg", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHICpuLoading(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/cpu_loading", "/proc/loadavg", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIDState(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/dstate", "/proc/pressure/cpu", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIEmcdrvIowait(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/emcdrv_iowait", "/proc/pressure/io", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIFsyncWait(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/fsync_wait", "/proc/pressure/io", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIIonWait(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/ion_wait", "/proc/pressure/memory", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIIowait(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/iowait", "/proc/pressure/io", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIIowaitHung(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/iowait_hung", "/proc/pressure/io", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIKswapdLoading(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kswapd_loading", "/proc/vmstat", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHISchedLatency(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/sched_latency", "/proc/schedstat", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIScmCall(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/scm_call", "/proc/sched_debug", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getHIUfsFeature(::aidl::vendor::oplus::hardware::performance::ProcReqHal* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/ufs_feature", "/sys/devices/platform/soc/1d84000.ufshc/health_descriptor/life_time_estimation_a", nullptr};
    fill_proc_req(c, _aidl_return);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getKernelVersion(int32_t* _aidl_return) {
    *_aidl_return = read_kernel_version();
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getKmallocDebug(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_debug", "/proc/oplus_mem/memleak_detect/kmalloc_debug", "/proc/slabinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getKmallocOrigin(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_origin", "/proc/oplus_mem/memleak_detect/kmalloc_origin", "/proc/slabinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getKmallocUsed(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_used", "/proc/oplus_mem/memleak_detect/kmalloc_used", "/proc/slabinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getMemMonitor(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_mem/memory_monitor", "/proc/memory_monitor", "/proc/meminfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getOswapVersion(int32_t* _aidl_return) {
    *_aidl_return = -1;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getUfsSignalRecordUpload(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/ufs_signalShow/record_upload", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getUfsplusHpbStatus(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/devinfo/ufsplus_status", nullptr};
    *_aidl_return = read_int_scan_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getUfsplusTwStatus(int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/devinfo/ufsplus_status", nullptr};
    *_aidl_return = read_int_scan_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getVmallocDebug(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/vmalloc_debug", "/proc/vmallocinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getVmallocHashCal(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/vmalloc_hash_cal", "/proc/oplus_mem/memleak_detect/vmalloc_hash_cal", "/proc/vmallocinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getVmallocUsed(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/vmalloc_used", "/proc/oplus_mem/memleak_detect/vmalloc_used", "/proc/vmallocinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getallocwait(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/alloc_wait", "/proc/pressure/memory", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getdstate(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/dstate", "/proc/pressure/cpu", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getfsyncwait(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/fsync_wait", "/proc/pressure/io", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getionwait(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/ion_wait", "/proc/pressure/memory", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getiowait(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/iowait", "/proc/pressure/io", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getschedlatency(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/sched_latency", "/proc/schedstat", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::hybridswap_memcg_para_read(int32_t in_arg0, const std::string& in_arg1, std::string* _aidl_return) {
    static const char* const c[] = {"/dev/memcg/memory.usage_in_bytes", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::hybridswap_memcg_para_write(int32_t in_arg0, const std::string& in_arg1, const std::string& in_arg2, int32_t* _aidl_return) {
    // A52s has no OPlus hybridswap memcg control nodes; never return the numeric
    // value of /dev/memcg/apps/memory.swappiness (60) as a write status code.
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::hybridswap_zram_para_read(int32_t in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/sys/block/zram0/hybridswap_enable", "/sys/block/zram0/mm_stat", nullptr};
    (void)in_arg0;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::hybridswap_zram_para_write(int32_t in_arg0, const std::string& in_arg1, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/block/zram0/hybridswap_enable", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::isJankTaskTrackEnable(bool* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track_enable", nullptr};
    *_aidl_return = (read_int_scan_first(c) != 0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::perProcessMemReadahead(int32_t in_arg0, int32_t in_arg1, int32_t in_arg2, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/process_reclaim", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::perProcessMemReclaim(int32_t in_arg0, int32_t in_arg1, int32_t in_arg2, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/process_reclaim", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readCallStack(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/callstack", "/proc/self/stack", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readClmEnable(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_enable", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readClmHighLoadAll(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_highload_all", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readClmHighLoadGrp(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_highload_grp", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readClmLowLoadGrp(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_lowload_grp", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readCpuTaskstats(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_cpustats", "/proc/uid_cputime/show_uid_stat", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readDBacktrace(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/d_backtrace", "/proc/self/stack", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readDConvert(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/d_convert", "/proc/sched_debug", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readFgFreqsThreshold(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/fg_freqs_threshold", "/sys/devices/system/cpu/cpufreq/policy0/scaling_min_freq", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readIOBacktrace(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/io_backtrace", "/proc/self/stack", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readIomonitorInfo(const std::string& in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/IoMonitor/uid_io_show", "/proc/uid_io/stats", nullptr};
    (void)in_arg0;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankCpuIndicator(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/load_indicator", "/proc/loadavg", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankCpuInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/cpu_info", "/proc/cpuinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankCpuInfoSig(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/cpu_info_sig", "/proc/cpuinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankCpuLoad(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/cpu_load", "/proc/loadavg", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankCpuLoad32(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/cpu_load32", "/proc/loadavg", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankCpuLoad32Scale(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/cpu_load32_scale", "/proc/loadavg", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankTaskTrack(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankTaskTrackByPid(int32_t in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track", nullptr};
    (void)in_arg0;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readJankVersion(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/version", "/proc/version", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readKmallocDebugCreate(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_debug_create", "/proc/oplus_mem/memleak_detect/kmalloc_debug_create", "/proc/slabinfo", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readLimitTable(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/limit_table", "/proc/sched_debug", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readMemleakDetectThread(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/memleak_detect_thread", "/proc/oplus_mem/memleak_detect/memleak_detect_thread", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readMemoryByPids(const std::vector<int32_t>& in_arg0, int32_t in_arg1, ::aidl::vendor::oplus::hardware::performance::ProcMemStatRet* _aidl_return) {
    // Verified against donor Performance::readMemoryByPids (0x25268..0x254b8):
    //   - status == 0 on success (status == 1 on failure)
    //   - empty pids list enumerates all /proc/<pid> entries (capped at 400)
    (void)in_arg1;
    _aidl_return->status = 0;
    _aidl_return->arrMs.clear();
    if (in_arg0.empty()) {
        DIR* d = ::opendir("/proc");
        if (!d) {
            _aidl_return->status = 1;
            return ::ndk::ScopedAStatus::ok();
        }
        while (struct dirent* e = ::readdir(d)) {
            if (_aidl_return->arrMs.size() >= kMaxProcEnum) break;
            if (!is_numeric_name(e->d_name)) continue;
            int32_t pid = parse_leading_int(e->d_name);
            ProcMemStat st {};
            if (read_proc_mem_stat(pid, nullptr, &st)) {
                _aidl_return->arrMs.push_back(std::move(st));
            }
        }
        ::closedir(d);
        return ::ndk::ScopedAStatus::ok();
    }
    for (int32_t pid : in_arg0) {
        ProcMemStat st {};
        if (read_proc_mem_stat(pid, nullptr, &st)) {
            _aidl_return->arrMs.push_back(std::move(st));
        }
    }
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readMemoryByUids(const std::vector<int32_t>& in_arg0, int32_t in_arg1, ::aidl::vendor::oplus::hardware::performance::ProcMemStatRet* _aidl_return) {
    // Verified against donor Performance::readMemoryByUids (0x25684..0x25860):
    //   - status == 0 on success (status == 1 on failure)
    //   - returns per-process ProcMemStat records for all processes matching in_arg0 UIDs
    (void)in_arg1;
    _aidl_return->status = 0;
    _aidl_return->arrMs.clear();
    if (in_arg0.empty()) return ::ndk::ScopedAStatus::ok();
    DIR* d = ::opendir("/proc");
    if (!d) {
        _aidl_return->status = 1;
        return ::ndk::ScopedAStatus::ok();
    }
    while (struct dirent* e = ::readdir(d)) {
        if (_aidl_return->arrMs.size() >= kMaxProcEnum) break;
        if (!is_numeric_name(e->d_name)) continue;
        int32_t pid = parse_leading_int(e->d_name);
        if (pid <= 0) continue;
        std::string status = read_file((std::string("/proc/") + e->d_name + "/status").c_str());
        int32_t uid = -1;
        if (!parse_status_int(status, "Uid:", &uid)) continue;
        if (std::find(in_arg0.begin(), in_arg0.end(), uid) == in_arg0.end()) continue;
        ProcMemStat st {};
        if (read_proc_mem_stat(pid, &status, &st)) {
            _aidl_return->arrMs.push_back(std::move(st));
        }
    }
    ::closedir(d);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readNandswapProc(const std::string& in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/nandswap/fn_enable", "/proc/swaps", nullptr};
    (void)in_arg0;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readNormalizeRealTime(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_load_info/normalize_real_time", "/proc/pressure/cpu", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readNormalizeRunningTime(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_load_info/normalize_running_time", "/proc/pressure/cpu", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readOplusReserve3(int32_t in_arg0, int32_t in_arg1, std::string* _aidl_return) {
    static const char* const c[] = {"/dev/block/by-name/oplusreserve3", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readOsvelteVersion(::aidl::vendor::oplus::hardware::performance::OsvelteVersionRet* _aidl_return) {
    _aidl_return->status = 0;
    _aidl_return->major = 1;
    _aidl_return->minor = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readPidsSet(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/pids_set", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readRealTime(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_load_info/real_time", "/proc/uptime", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readRunningTime(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_load_info/running_time", "/proc/uptime", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readSchedInfoThreshold(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/sched_info_threshold", "/proc/sched_debug", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readSgeFreqInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/sgefreqinfo", "/proc/task_info/task_cpustats/sgefreqinfo", "/sys/class/kgsl/kgsl-3d0/gpuclk", "/sys/class/kgsl/kgsl-3d0/devfreq/cur_freq", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readSgeInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/sgeinfo", "/proc/task_info/task_cpustats/sgeinfo", "/sys/class/kgsl/kgsl-3d0/gpu_busy_percentage", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readStorageFeature(const std::string& in_arg0, const std::string& in_arg1, const std::string& in_arg2, std::string* _aidl_return) {
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_storage_feature_f2fs();
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTargetProcess(const std::string& in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_load_info/target_process", "/proc/self/comm", nullptr};
    (void)in_arg0;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTaskCpustatsEnable(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_cpustats/task_cpustats_enable", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTaskSchedInfo(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/version", "/proc/sched_debug", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTidsSet(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/tids_set", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readUxTaskTrack(int32_t in_arg0, int32_t in_arg1, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_scheduler/sched_assist/ux_task", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readVaFeature(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/va_feature", "/proc/oplus_mem/memleak_detect/va_feature", "/proc/self/maps", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readVersion(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/version", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::removeTaskTrackPid(int32_t in_arg0, int32_t in_arg1) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track", nullptr};
    write_int_first(c, static_cast<int32_t>(in_arg0));
    (void)in_arg1;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::searchAcmNomediaDirName(const std::string& in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setAcmOpstat(int32_t in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setDamonReclaimColdTime(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/damon_reclaim/parameters/min_age", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setDamonReclaimMonitoring(int32_t in_arg0, int32_t in_arg1, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/damon_reclaim/parameters/sample_interval", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setDamonReclaimQuota(int32_t in_arg0, int32_t in_arg1, int32_t in_arg2, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/damon_reclaim/parameters/quota_ms", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setDamonReclaimWmarks(int32_t in_arg0, int32_t in_arg1, int32_t in_arg2, int32_t in_arg3, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/damon_reclaim/parameters/wmarks_low", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    (void)in_arg3;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setFgUids(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/fg_info/fg_uids", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setFrameRate(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/sys/walt/frame_rate", "/proc/sys/kernel/frame_rate", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setImFlag(const std::string& in_arg0, const std::string& in_arg1) {
    static const char* const c[] = {"/proc/oplus_scheduler/sched_assist/im_flag", nullptr};
    write_first(c, in_arg0);
    (void)in_arg1;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setProcessReclaim(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/process_reclaim", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setSchedAssistImptTask(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/oplus_scheduler/sched_assist/sched_impt_task", "/proc/sys/kernel/sched_impt_tgid", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setSchedAssistScene(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/oplus_scheduler/sched_assist/sched_assist_scene", "/proc/sys/kernel/sched_assist_scene", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setSlideboost(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/sys/walt/slide_boost_enabled", "/proc/sys/kernel/slide_boost_enabled", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setTpdID(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/tpd/parameters/tpd_id", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setTpdSerialParams(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/module/tpd/parameters/tpd_cmds", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeClmEnable(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_enable", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeClmHighLoadAll(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_highload_all", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeClmHighLoadGrp(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_highload_grp", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeClmLowLoadGrp(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_lowload_grp", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeDBacktrace(const std::string& in_arg0) {
    (void)in_arg0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeFgFreqsThreshold(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/fg_freqs_threshold", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeIOBacktrace(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/io_backtrace", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeJankTaskTrackEnable(bool in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/task_track_enable", nullptr};
    write_int_first(c, static_cast<int32_t>(in_arg0));
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeKmallocDebugCreate(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_debug_create", "/proc/oplus_mem/memleak_detect/kmalloc_debug_create", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeKmallocDebugCreateWithType(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/kmalloc_debug_create", "/proc/oplus_mem/memleak_detect/kmalloc_debug_create", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeMemMonitor(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/memory_monitor", "/proc/oplus_mem/memory_monitor", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeMemleakDetectThread(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/memleak_detect_thread", "/proc/oplus_mem/memleak_detect/memleak_detect_thread", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeMonitorStatus(const std::string& in_arg0, int32_t* _aidl_return) {
    (void)in_arg0;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeNandswapProc(const std::string& in_arg0, const std::string& in_arg1, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/nandswap/fn_enable", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeOplusReserve3(int32_t in_arg0, int32_t in_arg1, const std::string& in_arg2, int32_t* _aidl_return) {
    static const char* const c[] = {"/dev/block/by-name/oplusreserve3", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writePidsSet(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/pids_set", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeSchedInfoThreshold(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/sched_info_threshold", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeStorageFeature(const std::string& in_arg0, const std::string& in_arg1, const std::string& in_arg2, const std::string& in_arg3, int32_t* _aidl_return) {
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    (void)in_arg3;
    *_aidl_return = 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTaskSchedInfo(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/task_sched_info_enable", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTidsSet(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/task_info/task_sched_info/tids_set", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeUxState(const std::string& in_arg0, const std::string& in_arg1, const std::string& in_arg2, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_scheduler/sched_assist/ux_task", nullptr};
    (void)in_arg0;
    (void)in_arg1;
    (void)in_arg2;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeVaFeature(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_healthinfo/va_feature", "/proc/oplus_mem/memleak_detect/va_feature", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setFreqGoverner(const std::string& in_arg0, const std::vector<int32_t>& in_arg1, int32_t* _aidl_return) {
    *_aidl_return = set_freq_governor_a52s(in_arg0, in_arg1);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::enableAudioPerf(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/proc/oplus_scheduler/sched_assist/audio/enable", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTmemoryMemory(const std::string& in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTmemorySwitch(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTmemoryFlushBusy(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTmemoryFlushIdle(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTmemoryCapacity(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeTmemoryHighWaterRatio(int32_t in_arg0, int32_t* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    (void)in_arg0;
    *_aidl_return = read_int_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTmemorySysdirtypages(std::string* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTmemoryDirtypages(std::string* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTmemoryErrorStat(std::string* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readTmemoryIoLatency(std::string* _aidl_return) {
    static const char* const c[] = {"/sys/tmemory/", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getClmThreshold(int32_t in_arg0, std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_report_threshold", nullptr};
    (void)in_arg0;
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getClmMuxSwitch(std::string* _aidl_return) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_mux_switch", nullptr};
    *_aidl_return = read_first(c);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setClmThreshold(const std::string& in_arg0, int32_t in_arg1) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_report_threshold", nullptr};
    write_first(c, in_arg0);
    (void)in_arg1;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setClmMuxSwitch(const std::string& in_arg0) {
    static const char* const c[] = {"/proc/jank_info/cpu_jank_info/clm_mux_switch", nullptr};
    write_first(c, in_arg0);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setWakeSeedThread(const std::string& in_handle, bool in_arg1, bool in_arg2, int32_t* _aidl_return) {
    std::string msg = in_handle + ";" + (in_arg2 ? "1" : "0") + ";" + (in_arg1 ? "1" : "0");
    int rc = write_file_errno(kNodeRtInfo, msg);
    if (rc < 0) {
        *_aidl_return = rc;
        return ::ndk::ScopedAStatus::ok();
    }
    std::string text = read_file(kNodeRtInfo);
    *_aidl_return = text.empty() ? -1 : parse_leading_int(text);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::getWakeThreadsAffinityOrdered(const std::string& in_handle, int32_t in_size, ::aidl::vendor::oplus::hardware::performance::TaskWakeInfo* _aidl_return) {
    _aidl_return->ret = kWakeRetErr;
    _aidl_return->list.clear();
    if (in_size < 0 || write_file_errno(kNodeWakerInfo, in_handle) < 0) {
        return ::ndk::ScopedAStatus::ok();
    }
    std::string text = trim_ws(read_file(kNodeWakerInfo));
    if (text.empty() || text == "NULL") {
        return ::ndk::ScopedAStatus::ok();
    }
    _aidl_return->ret = kWakeRetOk;
    if (in_size == 0) return ::ndk::ScopedAStatus::ok();
    std::istringstream lines(text);
    std::string line;
    while (std::getline(lines, line)) {
        std::vector<std::string> f;
        size_t pos = 0;
        while (pos <= line.size()) {
            size_t sep = line.find(';', pos);
            if (sep == std::string::npos) {
                f.push_back(line.substr(pos));
                break;
            }
            f.push_back(line.substr(pos, sep - pos));
            pos = sep + 1;
        }
        if (f.size() < 7) continue;
        ThreadInfo ti {};
        ti.pid = parse_leading_int(f[0]);
        ti.tid = parse_leading_int(f[1]);
        ti.totalWakeCnt = parse_leading_int(f[2]);
        ti.utils = parse_leading_int(f[3]);
        ti.sourcePid = parse_leading_int(f[4]);
        ti.nice = parse_leading_int(f[5]);
        ti.wakeCnt = parse_leading_int(f[6]);
        _aidl_return->list.push_back(ti);
        if (static_cast<int32_t>(_aidl_return->list.size()) >= in_size) break;
    }
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::setExtSchedProp(const std::string& in_first, const std::string& in_second) {
    // ColorOS 17 donor logs on open/write failure and always returns AStatus::ok().
    std::string msg = in_first + " " + in_second;
    (void)write_file_errno(kNodeSchedProp, msg);
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::readMMParameters(::aidl::vendor::oplus::hardware::performance::MmWatermarkScale in_scale, std::string* _aidl_return) {
    // ColorOS 17 donor returns "-ERROR" when scale != 0 or read fails.
    *_aidl_return = "-ERROR";
    if (static_cast<int32_t>(in_scale) == 0) {
        std::string text = trim_trailing_newlines(read_file(kNodeWatermark));
        if (!text.empty()) *_aidl_return = std::move(text);
    }
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeMMParameters(::aidl::vendor::oplus::hardware::performance::MmWatermarkScale in_scale, const std::string& in_value, int32_t* _aidl_return) {
    int32_t val = 0;
    if (static_cast<int32_t>(in_scale) != 0 || !parse_strict_int32(in_value, &val) ||
        val < kMmWatermarkMin || val > kMmWatermarkMax) {
        *_aidl_return = kMmEinval;
        return ::ndk::ScopedAStatus::ok();
    }
    int rc = write_file_errno(kNodeWatermark, std::to_string(val));
    *_aidl_return = (rc < 0) ? rc : 0;
    return ::ndk::ScopedAStatus::ok();
}

::ndk::ScopedAStatus PerfHal::writeHoraeQmi(const std::string& in_value, int32_t* _aidl_return) {
    // ColorOS 17 donor Performance::writeHoraeQmi:
    //   open(/proc/horae_qmi, O_WRONLY) < 0 -> -2 (-ENOENT)
    //   else -> write() return value (bytes written or -1)
    int fd = ::open(kNodeHoraeQmi, O_WRONLY | O_CLOEXEC);
    if (fd < 0) {
        *_aidl_return = kHoraeOpenErr;
        return ::ndk::ScopedAStatus::ok();
    }
    ssize_t n = ::write(fd, in_value.data(), in_value.size());
    ::close(fd);
    *_aidl_return = (n < 0) ? -1 : static_cast<int32_t>(n);
    return ::ndk::ScopedAStatus::ok();
}
