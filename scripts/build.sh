#!/bin/bash
# OplusPerf/scripts/build.sh
#
# Standalone host build of the ColorOS 17 V5 OPlus Performance HAL for
# Samsung Galaxy A52s 5G (SM7325 / aarch64-linux-android) using the Android NDK.
#
# Generates the AIDL V5 NDK backend (hash ae5dbae1f1d35dcb2c795c46ea9d9950f813e739)
# from aidl/, compiles it with the A52s-adapted PerfHal service, links strictly
# against LL-NDK libraries (libbinder_ndk.so, liblog.so, libc/libm/libdl + static
# libc++), and verifies DT_NEEDED + embedded identity strings.
# Never modifies target/ or flashes the device.
set -euo pipefail

HERE="$(dirname "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")")"
CRATE="$HERE"
ROM_TREE="${ROM_TREE:-$HERE/../../../target}"
AIDL_BIN="${AIDL_BIN:-/home/spize/dev/Android/Sdk/build-tools/34.0.0/aidl}"
NDK="${ANDROID_NDK_HOME:-/home/spize/dev/Android/Sdk/ndk/27.0.12077973}"

V5_VERSION="5"
V5_HASH="ae5dbae1f1d35dcb2c795c46ea9d9950f813e739"

RED=$'\033[1;31m'; GRN=$'\033[1;32m'; YEL=$'\033[1;33m'; NC=$'\033[0m'

[[ -x "$AIDL_BIN" ]] || { echo -e "${RED}no aidl at $AIDL_BIN${NC}"; exit 1; }
if [[ ! -x "$NDK/bin/clang++" ]]; then
    for cand in "$NDK"/toolchains/llvm/prebuilt/*/; do
        [[ -x "${cand}bin/clang++" ]] && NDK="${cand%/}" && break
    done
fi
[[ -x "$NDK/bin/clang++" ]] || { echo -e "${RED}no usable NDK${NC}"; exit 1; }
echo -e "${GRN}NDK:${NC} $NDK"
echo -e "${GRN}aidl:${NC} $AIDL_BIN"

SYSROOT="$NDK/sysroot/usr/include"
BUILD="$CRATE/build"
GEN="$BUILD/gen"
rm -rf "$BUILD"; mkdir -p "$GEN/ndk" "$GEN/hdr" "$BUILD/obj"

# --- 1. generate the ColorOS 17 V5 AIDL NDK backend -------------------------
AIDLROOT="$CRATE/aidl"
PKG="$AIDLROOT/vendor/oplus/hardware/performance"
AIDL_SRCS=(
    "$PKG/IPerformance.aidl"
    "$PKG/ProcReqHal.aidl"
    "$PKG/ProcReqItemHal.aidl"
    "$PKG/ProcMemStat.aidl"
    "$PKG/ProcMemStatRet.aidl"
    "$PKG/OsvelteVersionRet.aidl"
    "$PKG/ThreadInfo.aidl"
    "$PKG/TaskWakeInfo.aidl"
    "$PKG/MmWatermarkScale.aidl"
)
"$AIDL_BIN" -I "$AIDLROOT" --structured --stability=vintf --lang=ndk \
    --version "$V5_VERSION" --hash="$V5_HASH" \
    -o "$GEN/ndk" -h "$GEN/hdr" \
    "${AIDL_SRCS[@]}"
echo -e "${GRN}aidl V${V5_VERSION} backend:${NC} $(ls "$GEN/ndk/vendor/oplus/hardware/performance/"*.cpp | wc -l) sources, $(find "$GEN/hdr" -name '*.h' | wc -l) headers"

python3 "$CRATE/scripts/inject_reserved.py" \
    "$GEN/ndk/vendor/oplus/hardware/performance/IPerformance.cpp" \
    "$V5_HASH" "$V5_VERSION"

# --- 2. compile --------------------------------------------------------------
CXX="$NDK/bin/clang++"
TARGET="aarch64-linux-android30"
CXXFLAGS=(-std=c++17 -fPIC -ffunction-sections -fdata-sections -DBINDER_STABILITY_SUPPORT -Wall -Wextra -Werror -Wno-unused-parameter -Wno-deprecated-declarations -O2 --target="$TARGET" -stdlib=libc++ -I "$GEN/hdr" -I "$CRATE/src/compat_include" -I "$SYSROOT")

SRCS=(
    "$GEN/ndk/vendor/oplus/hardware/performance/"*.cpp
    "$CRATE/src/PerfHal.cpp"
    "$CRATE/src/main.cpp"
)

echo -e "${GRN}compiling${NC} ${#SRCS[@]} translation units..."
OBJS=()
for s in "${SRCS[@]}"; do
    o="$BUILD/obj/$(basename "${s%.cpp}").o"
    # Generated aidl sources may trigger minor warnings; keep -Werror on our own src/
    if [[ "$s" == "$CRATE/src/"* ]]; then
        "$CXX" "${CXXFLAGS[@]}" -c "$s" -o "$o"
    else
        "$CXX" -std=c++17 -fPIC -ffunction-sections -fdata-sections -DBINDER_STABILITY_SUPPORT -Wno-deprecated-declarations -O2 --target="$TARGET" -stdlib=libc++ -I "$GEN/hdr" -I "$CRATE/src/compat_include" -I "$SYSROOT" -c "$s" -o "$o"
    fi
    OBJS+=("$o")
done

# --- 3. link strictly against LL-NDK (libbinder_ndk + liblog + static libc++) -
V64="$ROM_TREE/system/system/lib64"
[[ -f "$V64/libbinder_ndk.so" ]] || V64="$ROM_TREE/vendor/lib64"
[[ -f "$V64/libbinder_ndk.so" ]] || { echo -e "${RED}libbinder_ndk.so not found under ROM_TREE=$ROM_TREE${NC}"; exit 1; }

SYSROOT_LIB="$NDK/sysroot/usr/lib/aarch64-linux-android"
OUT="$BUILD/vendor-oplus-hardware-performance-V1-service"
echo -e "${GRN}linking${NC} (LL-NDK libbinder_ndk from $V64; static libc++)"
"$CXX" --target="$TARGET" -stdlib=libc++ -fPIC -pie \
    -Wl,-z,relro,-z,now -Wl,--gc-sections -Wl,--as-needed \
    "${OBJS[@]}" "$SYSROOT_LIB/libc++_static.a" "$SYSROOT_LIB/libc++abi.a" \
    -o "$OUT" \
    -L "$V64" -Wl,--no-as-needed -lbinder_ndk -llog -Wl,--as-needed
"$NDK/bin/llvm-strip" --strip-unneeded "$OUT"

echo
echo -e "${GRN}artifact${NC} $OUT ($(stat -c%s "$OUT") bytes)"
file "$OUT" | sed 's/^/  /'
echo -e "${GRN}DT_NEEDED${NC}"
"$NDK/bin/llvm-readelf" -d "$OUT" | grep NEEDED | sed 's/^/  /'

# --- 4. verify every DT_NEEDED is LL-NDK / bionic core -----------------------
LLNDK_ALLOWED="^(libc\.so|libdl\.so|libm\.so|liblog\.so|libbinder_ndk\.so)$"
fail=0
while read -r lib; do
    if [[ "$lib" =~ $LLNDK_ALLOWED ]]; then
        echo "  OK   $lib (LL-NDK / bionic core)"
    else
        echo "  FAIL $lib is NOT LL-NDK — unexpected vendor/system dependency"; fail=1
    fi
done < <("$NDK/bin/llvm-readelf" -d "$OUT" | awk '/NEEDED/ {gsub(/[][]/,"",$5); print $5}')
[[ $fail -eq 0 ]] || { echo -e "${RED}unexpected DT_NEEDED — do not stage${NC}"; exit 1; }

# --- 5. verify embedded V5 identity + VINTF stability symbol -----------------
echo -e "${GRN}verifying V5 identity & VINTF stability${NC}"
for s in "vendor.oplus.hardware.performance.IPerformance/default" \
         "$V5_HASH" \
         "OplusPerfHAL"; do
    n=$("$NDK/bin/llvm-strings" "$OUT" | grep -c -F "$s" || true)
    [[ "$n" -ge 1 ]] || { echo -e "${RED}MISSING identity string: $s${NC}"; exit 1; }
    printf '  OK   %-58s found (%s)\n' "$s" "$n"
done
UNDEF_SYMS="$("$NDK/bin/llvm-nm" -D --undefined-only "$OUT")"
grep -q "AIBinder_markVintfStability" <<< "$UNDEF_SYMS" \
    || { echo -e "${RED}MISSING AIBinder_markVintfStability import!${NC}"; exit 1; }
echo "  OK   AIBinder_markVintfStability imported"

# --- 5b. verify zero Treble-violating or cross-wired fallback strings ---------
BIN_STRINGS="$("$NDK/bin/llvm-strings" "$OUT")"
for bad in "persist.sys." "/proc/self/stack" "/proc/self/maps" "/proc/self/comm" \
           "/proc/sched_debug" "/proc/slabinfo" "/proc/vmallocinfo" \
           "/proc/loadavg" "/proc/meminfo" "/sys/tmemory/" \
           "/proc/pressure/" "/proc/vmstat" "/proc/schedstat" "gpu_busy_percentage"; do
    if grep -q -F "$bad" <<< "$BIN_STRINGS"; then
        echo -e "${RED}FORBIDDEN string found in vendor HAL binary: $bad${NC}"
        exit 1
    fi
done
echo "  OK   no persist.sys.* or cross-wired /proc/sysfs fallback strings"

# --- 6. build the V5 end-to-end IPC probe ------------------------------------
if [[ -f "$CRATE/tools/ipc_probe.cpp" ]]; then
    PROBE="$BUILD/ipc_probe"
    echo
    echo -e "${GRN}building V5 IPC probe${NC}"
    "$CXX" "${CXXFLAGS[@]}" -c "$CRATE/tools/ipc_probe.cpp" -o "$BUILD/obj/ipc_probe.o"
    AIDL_OBJS=()
    for s in "$GEN/ndk/vendor/oplus/hardware/performance/"*.cpp; do
        AIDL_OBJS+=("$BUILD/obj/$(basename "${s%.cpp}").o")
    done
    "$CXX" --target="$TARGET" -stdlib=libc++ -fPIC -pie \
        -Wl,-z,relro,-z,now -Wl,--as-needed \
        "$BUILD/obj/ipc_probe.o" "$BUILD/obj/PerfHal.o" "${AIDL_OBJS[@]}" \
        "$SYSROOT_LIB/libc++_static.a" "$SYSROOT_LIB/libc++abi.a" \
        -o "$PROBE" \
        -L "$V64" -Wl,--no-as-needed -lbinder_ndk -llog -Wl,--as-needed
    "$NDK/bin/llvm-strip" --strip-unneeded "$PROBE"
    echo -e "${GRN}probe${NC} $PROBE ($(stat -c%s "$PROBE") bytes)"
fi

echo -e "${GRN}BUILD_OK${NC}"
