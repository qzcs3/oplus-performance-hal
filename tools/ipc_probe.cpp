// OplusPerf/tools/ipc_probe.cpp
//
// End-to-end ColorOS 17 V5 wire-compatibility & A52s SM7325 hardware probe.
// Calls the live IPerformance service (default or OPLUS_PERF_INSTANCE suffix)
// over real Android Binder and asserts V5 version/hash, parcelable wire
// formats, SM7325/Adreno 642L/UFS/F2FS/DDR telemetry, and safe negative/edge
// behavior without mutating any persistent device state.
#include <android/binder_ibinder.h>
#include <android/binder_status.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <string>
#include <unistd.h>
#include <vector>

#include <aidl/vendor/oplus/hardware/performance/BpPerformance.h>
#include <aidl/vendor/oplus/hardware/performance/IPerformance.h>
#include <aidl/vendor/oplus/hardware/performance/MmWatermarkScale.h>
#include <aidl/vendor/oplus/hardware/performance/OsvelteVersionRet.h>
#include <aidl/vendor/oplus/hardware/performance/ProcMemStatRet.h>
#include <aidl/vendor/oplus/hardware/performance/ProcReqHal.h>
#include <aidl/vendor/oplus/hardware/performance/TaskWakeInfo.h>
#include "../src/PerfHal.h"

extern "C" {
AIBinder* AServiceManager_checkService(const char* instance);
void ABinderProcess_startThreadPool(void);
}

using aidl::vendor::oplus::hardware::performance::BpPerformance;
using aidl::vendor::oplus::hardware::performance::IPerformance;
using aidl::vendor::oplus::hardware::performance::MmWatermarkScale;
using aidl::vendor::oplus::hardware::performance::OsvelteVersionRet;
using aidl::vendor::oplus::hardware::performance::ProcMemStatRet;
using aidl::vendor::oplus::hardware::performance::ProcReqHal;
using aidl::vendor::oplus::hardware::performance::TaskWakeInfo;

static const char* kDescriptor = "vendor.oplus.hardware.performance.IPerformance";
static const char* kExpectedHash = "ae5dbae1f1d35dcb2c795c46ea9d9950f813e739";

#define P(fmt, ...) printf(fmt "\n", ##__VA_ARGS__)

int main(int argc, char** argv) {
    ABinderProcess_startThreadPool();

    std::shared_ptr<PerfHal> local_hal;
    std::shared_ptr<IPerformance> svc;
    if (argc > 1 && std::strcmp(argv[1], "--local") == 0) {
        // Force full AParcel + AIBinder_transact + onTransact wire round-trip
        // against a live in-process PerfHal instance on real A52s hardware.
        local_hal = ::ndk::SharedRefBase::make<PerfHal>();
        ::ndk::SpAIBinder binder = local_hal->asBinder();
        svc = ::ndk::SharedRefBase::make<BpPerformance>(binder);
        P("OK: running in --local full-AParcel transact loopback mode");
    } else {
        std::string instance = std::string(kDescriptor) + "/default";
        if (const char* suffix = std::getenv("OPLUS_PERF_INSTANCE"); suffix && suffix[0] != '\0') {
            instance = std::string(kDescriptor) + "/" + suffix;
        }

        AIBinder* raw = AServiceManager_checkService(instance.c_str());
        if (raw == nullptr) {
            P("FAIL: %s not found (AServiceManager_checkService returned null)", instance.c_str());
            return 2;
        }
        P("OK: found %s", instance.c_str());

        ::ndk::SpAIBinder binder(raw);
        svc = IPerformance::fromBinder(binder);
        if (svc == nullptr) {
            P("FAIL: fromBinder returned null");
            return 2;
        }
    }

    int fails = 0;
    auto check_st = [&](const char* what, const ::ndk::ScopedAStatus& st) -> bool {
        if (!st.isOk()) {
            P("  FAIL %-30s status=%s", what, st.getDescription().c_str());
            ++fails;
            return false;
        }
        return true;
    };
    auto expect = [&](const char* what, bool cond, const char* detail) {
        if (!cond) {
            P("  FAIL %-30s (%s)", what, detail);
            ++fails;
        } else {
            P("  PASS %-30s -> %s", what, detail);
        }
    };

    // 1. V5 interface version & hash
    {
        int32_t ver = -1;
        auto st = svc->getInterfaceVersion(&ver);
        if (check_st("getInterfaceVersion", st)) {
            expect("getInterfaceVersion==5", ver == 5, std::to_string(ver).c_str());
        }
    }
    {
        std::string hash;
        auto st = svc->getInterfaceHash(&hash);
        if (check_st("getInterfaceHash", st)) {
            expect("getInterfaceHash==V5", hash == kExpectedHash, hash.c_str());
        }
    }

    // 2. A52s SM7325 hardware telemetry reads
    {
        int32_t kv = -1;
        auto st = svc->getKernelVersion(&kv);
        if (check_st("getKernelVersion", st)) {
            expect("getKernelVersion==504", kv == 504, std::to_string(kv).c_str());
        }
    }
    {
        std::string v;
        auto st = svc->getDdrResidency(&v);
        if (check_st("getDdrResidency", st)) {
            expect("getDdrResidency non-empty", !v.empty(),
                   (std::to_string(v.size()) + " bytes").c_str());
        }
    }
    {
        std::string v;
        auto st = svc->getDevinfoUfsInfo(&v);
        if (check_st("getDevinfoUfsInfo", st)) {
            expect("getDevinfoUfsInfo non-empty", !v.empty(), v.c_str());
        }
    }
    {
        std::string v;
        auto st = svc->getDevinfoUfsVersionInfo(&v);
        if (check_st("getDevinfoUfsVersionInfo", st)) {
            expect("getDevinfoUfsVersionInfo", !v.empty(), v.c_str());
        }
    }
    {
        std::string v;
        auto st = svc->getF2fsMovedBlks(&v);
        if (check_st("getF2fsMovedBlks", st)) {
            bool all_digits = !v.empty();
            for (char c : v) if (c < '0' || c > '9') all_digits = false;
            expect("getF2fsMovedBlks digits", all_digits, v.c_str());
        }
    }
    {
        std::string v;
        auto st = svc->readSgeFreqInfo(&v);
        if (check_st("readSgeFreqInfo", st)) {
            long hz = std::strtol(v.c_str(), nullptr, 10);
            expect("readSgeFreqInfo Adreno642L", hz >= 180000000 && hz <= 560000000, v.c_str());
        }
    }
    {
        std::string v;
        auto st = svc->readSgeInfo(&v);
        if (check_st("readSgeInfo", st)) {
            expect("readSgeInfo clean sentinel (no gpu_busy_percentage)", v.empty(),
                   v.empty() ? "<empty>" : v.c_str());
        }
    }

    {
        std::string v;
        auto st = svc->getDevinfoDDRInfo(&v);
        if (check_st("getDevinfoDDRInfo", st)) {
            bool not_residency = (v.find("LPM 1:") == std::string::npos);
            expect("getDevinfoDDRInfo not LPM dump", not_residency,
                   v.empty() ? "<empty>" : v.c_str());
        }
    }
    {
        std::string v;
        auto st = svc->readStorageFeature("f2fs", "userdata", "stat", &v);
        if (check_st("readStorageFeature", st)) {
            expect("readStorageFeature dynamic F2FS", !v.empty(),
                   (std::to_string(v.size()) + " bytes").c_str());
        }
    }
    {
        int32_t rc = -1;
        auto st = svc->hybridswap_memcg_para_write(0, "apps", "60", &rc);
        if (check_st("hybridswap_memcg_para_write", st)) {
            expect("hybridswap_memcg_para_write==0", rc == 0, std::to_string(rc).c_str());
        }
    }
    {
        std::string v;
        auto st = svc->getExt4FragScore("../../../version", &v);
        if (check_st("getExt4FragScore traversal", st)) {
            expect("getExt4FragScore blocks ..", v.empty(),
                   v.empty() ? "<blocked>" : v.c_str());
        }
    }
    {
        // Rule 6 regression: absent OPlus subsystems must return clean sentinels,
        // never cross-wired /proc/meminfo, /proc/self/*, /proc/sched_debug,
        // /proc/slabinfo, /proc/vmallocinfo, /proc/loadavg, or /proc/version.
        int32_t memMon = -1;
        std::string sMemMon, sCallStack, sTarget, sVa, sJankVer, sJankLoad, sKmalloc, sVmalloc, sHswap;
        ProcReqHal rScm {};
        if (check_st("existMemMonitor", svc->existMemMonitor(&memMon)) &&
            check_st("getMemMonitor", svc->getMemMonitor(&sMemMon)) &&
            check_st("readCallStack", svc->readCallStack(&sCallStack)) &&
            check_st("readTargetProcess", svc->readTargetProcess("", &sTarget)) &&
            check_st("readVaFeature", svc->readVaFeature(&sVa)) &&
            check_st("readJankVersion", svc->readJankVersion(&sJankVer)) &&
            check_st("readJankCpuLoad", svc->readJankCpuLoad(&sJankLoad)) &&
            check_st("getHIScmCall", svc->getHIScmCall(&rScm)) &&
            check_st("getKmallocDebug", svc->getKmallocDebug(&sKmalloc)) &&
            check_st("getVmallocDebug", svc->getVmallocDebug(&sVmalloc)) &&
            check_st("hybridswap_memcg_para_read", svc->hybridswap_memcg_para_read(0, "apps", &sHswap))) {
            expect("existMemMonitor==0 (no /proc/meminfo)", memMon == 0, std::to_string(memMon).c_str());
            expect("no cross-wired /proc fallbacks",
                   sMemMon.empty() && sCallStack.empty() && sTarget.empty() && sVa.empty() &&
                   sJankVer.empty() && sJankLoad.empty() && rScm.proc.empty() &&
                   sKmalloc.empty() && sVmalloc.empty() && sHswap.empty(),
                   "all empty");
        }
    }

    // 3. Parcelable wire round-trips (OsvelteVersionRet, ProcReqHal, ProcMemStatRet)
    {
        OsvelteVersionRet r {};
        auto st = svc->readOsvelteVersion(&r);
        if (check_st("readOsvelteVersion", st)) {
            char buf[64];
            std::snprintf(buf, sizeof(buf), "status=%d %d.%d", r.status, r.major, r.minor);
            expect("readOsvelteVersion", r.status == 0 && r.major == 1 && r.minor == 0, buf);
        }
    }
    {
        ProcReqHal r {};
        auto st = svc->getHIAllocWait(&r);
        if (check_st("getHIAllocWait", st)) {
            expect("getHIAllocWait clean sentinel (no PSI)", r.proc.empty(),
                   r.proc.empty() ? "<empty>" : r.proc.c_str());
        }
    }
    {
        ProcMemStatRet r {};
        auto st = svc->readMemoryByPids({static_cast<int32_t>(getpid())}, 0, &r);
        if (check_st("readMemoryByPids(self)", st)) {
            char buf[128];
            std::snprintf(buf, sizeof(buf), "status=%d count=%zu pss=%d vss=%d fds=%d",
                          r.status, r.arrMs.size(),
                          r.arrMs.empty() ? -1 : r.arrMs[0].pss,
                          r.arrMs.empty() ? -1 : r.arrMs[0].vss,
                          r.arrMs.empty() ? -1 : r.arrMs[0].nrFds);
            expect("readMemoryByPids(self)",
                   r.status == 0 && r.arrMs.size() == 1 && r.arrMs[0].vss > 0 && r.arrMs[0].nrFds > 0, buf);
        }
    }
    {
        ProcMemStatRet rMeta {}, rFds {};
        auto st1 = svc->readMemoryByPids({static_cast<int32_t>(getpid())}, 0x03, &rMeta);
        auto st2 = svc->readMemoryByPids({static_cast<int32_t>(getpid())}, 0x803, &rFds);
        if (check_st("readMemoryByPids(flag=0x03)", st1) &&
            check_st("readMemoryByPids(flag=0x803)", st2)) {
            char buf[128];
            std::snprintf(buf, sizeof(buf), "meta(fds=%d,pss=%d,vss=%d) withFds(fds=%d)",
                          rMeta.arrMs.empty() ? -1 : rMeta.arrMs[0].nrFds,
                          rMeta.arrMs.empty() ? -1 : rMeta.arrMs[0].pss,
                          rMeta.arrMs.empty() ? -1 : rMeta.arrMs[0].vss,
                          rFds.arrMs.empty() ? -1 : rFds.arrMs[0].nrFds);
            expect("readMemoryByPids flag bit11 skips /fd",
                   rMeta.status == 0 && rMeta.arrMs.size() == 1 &&
                   rMeta.arrMs[0].nrFds == 0 && rMeta.arrMs[0].pss == 0 && rMeta.arrMs[0].vss > 0 &&
                   rFds.status == 0 && rFds.arrMs.size() == 1 && rFds.arrMs[0].nrFds > 0,
                   buf);
        }
    }
    {
        ProcMemStatRet r {};
        auto st = svc->readMemoryByPids({1}, 0, &r);
        if (check_st("readMemoryByPids(init)", st)) {
            int16_t oom = r.arrMs.empty() ? 0 : static_cast<int16_t>(r.arrMs[0].oomScoreAdj);
            char buf[128];
            std::snprintf(buf, sizeof(buf), "status=%d comm=%s oom=%d file=%d shmem=%d vss=%d",
                          r.status,
                          r.arrMs.empty() ? "" : r.arrMs[0].comm.c_str(),
                          static_cast<int>(oom),
                          r.arrMs.empty() ? -1 : r.arrMs[0].file,
                          r.arrMs.empty() ? -1 : r.arrMs[0].shmem,
                          r.arrMs.empty() ? -1 : r.arrMs[0].vss);
            expect("readMemoryByPids(1) oom=-1000",
                   r.status == 0 && r.arrMs.size() == 1 && oom == -1000 &&
                   r.arrMs[0].file > 0 && r.arrMs[0].vss > 0, buf);
        }
    }
    {
        ProcMemStatRet r {};
        auto st = svc->readMemoryByPids({}, 0, &r);
        if (check_st("readMemoryByPids(empty->all)", st)) {
            char buf[64];
            std::snprintf(buf, sizeof(buf), "status=%d count=%zu", r.status, r.arrMs.size());
            expect("readMemoryByPids({}) enumerates",
                   r.status == 0 && !r.arrMs.empty() && r.arrMs.size() <= 400, buf);
        }
    }
    {
        ProcMemStatRet r {};
        auto st = svc->readMemoryByPids({-1, 0}, 0, &r);
        if (check_st("readMemoryByPids(non-pos)", st)) {
            expect("readMemoryByPids({-1,0}) empty", r.status == 0 && r.arrMs.empty(),
                   std::to_string(r.arrMs.size()).c_str());
        }
    }
    {
        ProcMemStatRet r {};
        auto st = svc->readMemoryByUids({0}, 0, &r);
        if (check_st("readMemoryByUids(0)", st)) {
            bool all_root = !r.arrMs.empty();
            for (const auto& m : r.arrMs) {
                if (m.uid != 0 || m.pid <= 0) all_root = false;
            }
            char buf[64];
            std::snprintf(buf, sizeof(buf), "status=%d count=%zu", r.status, r.arrMs.size());
            expect("readMemoryByUids(0) per-proc", r.status == 0 && all_root, buf);
        }
    }

    // 4. V2-V5 appended methods (codes 170..175)
    {
        int32_t rc = 0;
        auto st = svc->setWakeSeedThread("probe", true, false, &rc);
        if (check_st("setWakeSeedThread(170)", st)) {
            expect("setWakeSeedThread absent=-2", rc == -2, std::to_string(rc).c_str());
        }
    }
    {
        TaskWakeInfo info {};
        auto st = svc->getWakeThreadsAffinityOrdered("probe", 8, &info);
        if (check_st("getWakeThreads(171)", st)) {
            expect("getWakeThreads ret=-1 empty", info.ret == -1 && info.list.empty(),
                   std::to_string(info.ret).c_str());
        }
    }
    {
        auto st = svc->setExtSchedProp("top", "0");
        if (check_st("setExtSchedProp(172)", st)) {
            expect("setExtSchedProp STATUS_OK", true, "OK");
        }
    }
    {
        std::string v;
        auto st = svc->readMMParameters(MmWatermarkScale::WATERMARK_SCALE_FACTOR, &v);
        if (check_st("readMMParameters(0)(173)", st)) {
            expect("readMMParameters(0) numeric", std::strtol(v.c_str(), nullptr, 10) > 0, v.c_str());
        }
        std::string errv;
        auto st2 = svc->readMMParameters(static_cast<MmWatermarkScale>(1), &errv);
        if (check_st("readMMParameters(1)(173)", st2)) {
            expect("readMMParameters(1)==-ERROR", errv == "-ERROR", errv.c_str());
        }
    }
    {
        int32_t rc1 = 0, rc2 = 0, rc3 = 0;
        auto st1 = svc->writeMMParameters(static_cast<MmWatermarkScale>(1), "100", &rc1);
        auto st2 = svc->writeMMParameters(MmWatermarkScale::WATERMARK_SCALE_FACTOR, "9999", &rc2);
        auto st3 = svc->writeMMParameters(MmWatermarkScale::WATERMARK_SCALE_FACTOR, "100abc", &rc3);
        if (check_st("writeMMParameters invalid scale", st1) &&
            check_st("writeMMParameters invalid range", st2) &&
            check_st("writeMMParameters trailing junk", st3)) {
            expect("writeMMParameters rejects bad", rc1 == -22 && rc2 == -22 && rc3 == -22,
                   (std::to_string(rc1) + "," + std::to_string(rc2) + "," + std::to_string(rc3)).c_str());
        }
    }
    {
        int32_t rc = 0;
        auto st = svc->writeHoraeQmi("probe", &rc);
        if (check_st("writeHoraeQmi(175)", st)) {
            expect("writeHoraeQmi absent=-2", rc == -2, std::to_string(rc).c_str());
        }
    }
    {
        int32_t rc_gov = 0, rc_pol = 0, rc_empty = -1;
        auto st1 = svc->setFreqGoverner("nonexistent_gov", {0}, &rc_gov);
        auto st2 = svc->setFreqGoverner("schedutil", {6}, &rc_pol);
        auto st3 = svc->setFreqGoverner("schedutil", {}, &rc_empty);
        if (check_st("setFreqGoverner bad gov", st1) &&
            check_st("setFreqGoverner bad policy", st2) &&
            check_st("setFreqGoverner empty", st3)) {
            expect("setFreqGoverner -22/-2/0",
                   rc_gov == -22 && rc_pol == -2 && rc_empty == 0,
                   (std::to_string(rc_gov) + "," + std::to_string(rc_pol) + "," + std::to_string(rc_empty)).c_str());
        }
    }

    P("\nSUMMARY: %s (%d failures)", fails == 0 ? "ALL_PASS" : "FAILED", fails);
    return fails == 0 ? 0 : 1;
}
