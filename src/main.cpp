// OplusPerf V5 service entry point (ColorOS 17 / A52s 5G SM7325).
// Registers vendor.oplus.hardware.performance.IPerformance/default on binder
// with VINTF stability (via BnPerformance::createBinder -> AIBinder_markVintfStability).
//
// Self-contained platform libbinder_ndk declarations avoid requiring an external
// AOSP source tree while linking strictly against LL-NDK libbinder_ndk.so.
#include <android/binder_ibinder.h>
#include <android/binder_status.h>
#include <android/log.h>

#include <cstdint>
#include <cstdlib>
#include <string>

#include "PerfHal.h"
#include "debug_log.h"

extern "C" {
binder_exception_t AServiceManager_addService(AIBinder* binder, const char* instance);
bool ABinderProcess_setThreadPoolMaxThreadCount(uint32_t numThreads);
void ABinderProcess_startThreadPool(void);
void ABinderProcess_joinThreadPool(void);
}

#define LOGI(...) \
    do { if (rianixia_debug::debug_enabled()) __android_log_print(ANDROID_LOG_INFO, "OplusPerfHAL", __VA_ARGS__); } while (0)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, "OplusPerfHAL", __VA_ARGS__)

static const char* kDescriptor = "vendor.oplus.hardware.performance.IPerformance";
static const char* kDefaultServiceName = "vendor.oplus.hardware.performance.IPerformance/default";

int main() {
    if (!ABinderProcess_setThreadPoolMaxThreadCount(4)) {
        LOGE("ABinderProcess_setThreadPoolMaxThreadCount(4) failed");
    }
    ABinderProcess_startThreadPool();

    auto hal = ::ndk::SharedRefBase::make<PerfHal>();
    ::ndk::SpAIBinder binder = hal->asBinder();

    std::string instance = kDefaultServiceName;
    if (const char* suffix = std::getenv("OPLUS_PERF_INSTANCE"); suffix && suffix[0] != '\0') {
        instance = std::string(kDescriptor) + "/" + suffix;
    }

    binder_exception_t st = AServiceManager_addService(binder.get(), instance.c_str());
    if (st != EX_NONE) {
        LOGE("failed to register %s (status %d)", instance.c_str(), static_cast<int>(st));
        return 1;
    }
    LOGI("registered %s (V5)", instance.c_str());
    ABinderProcess_joinThreadPool();
    return 0;
}
