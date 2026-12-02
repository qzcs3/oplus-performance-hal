// Centralized verbose-logging gate for this HAL.
//
// DEBUG/INFO/VERBOSE log calls must go through debug_enabled(). ERROR/WARN
// calls that report a genuine failure stay unconditional.
//
// Strictly reads a vendor property (never persist.sys.*) to avoid Treble
// system_prop SELinux denials under Enforcing mode.
#pragma once

#include <sys/system_properties.h>

#include <cstring>

namespace rianixia_debug {

inline bool debug_enabled() {
    char value[PROP_VALUE_MAX] = {};
    int len = __system_property_get("persist.vendor.rianixia.debug", value);
    if (len <= 0) return false;
    return std::strcmp(value, "1") == 0 || std::strcmp(value, "true") == 0;
}

}  // namespace rianixia_debug
