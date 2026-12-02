#pragma once

#include <android/binder_ibinder.h>

#ifdef __cplusplus
extern "C" {
#endif

// Platform LL-NDK binder stability entry points (exported by libbinder_ndk.so
// since API 30: AIBinder_markVintfStability@@LIBBINDER_NDK30).
void AIBinder_markVintfStability(AIBinder* binder);
void AIBinder_markSystemStability(AIBinder* binder);
void AIBinder_markVendorStability(AIBinder* binder);

// Platform binder transaction flag (AOSP binder_ibinder_platform.h, verified
// as 0x10000000 in ColorOS 17 vendor.oplus.hardware.performance-V5-ndk.so).
#ifndef FLAG_PRIVATE_LOCAL
enum {
    FLAG_PRIVATE_LOCAL = 0x10000000,
};
#endif

#ifdef __cplusplus
}
#endif
