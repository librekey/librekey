#!/usr/bin/env bash
# Build a distributable LibreKey firmware bundle from already-built ELFs.
#
# Usage: scripts/package.sh <dist-dir> <package-name> <ch32-elf> <esp32-elf> <partitions-csv> [<stm32-elf> <rp-elf>]
# Output: <dist-dir>/<package-name>/... and <dist-dir>/<package-name>.tar.gz
set -euo pipefail

if [[ $# -lt 5 || $# -gt 7 ]]; then
    echo "usage: $0 <dist-dir> <package-name> <ch32-elf> <esp32-elf> <partitions-csv> [<stm32-elf> <rp-elf>]" >&2
    exit 2
fi

dist="$1"
name="$2"
ch32_elf="$3"
esp32_elf="$4"
partitions="$5"
stm32_elf="${6:-}"
rp_elf="${7:-}"

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

inputs=("$ch32_elf" "$esp32_elf" "$partitions")
[[ -n "$stm32_elf" ]] && inputs+=("$stm32_elf")
[[ -n "$rp_elf" ]] && inputs+=("$rp_elf")
for f in "${inputs[@]}"; do
    if [[ ! -f "$f" ]]; then
        echo "error: missing input file: $f (run 'just build' first)" >&2
        exit 1
    fi
done

stage="$dist/$name"
rm -rf "$stage"
mkdir -p "$stage/docs"

cp "$ch32_elf" "$stage/librekey-ch32v203.elf"
cp "$esp32_elf" "$stage/librekey-esp32c3.elf"
cp "$partitions" "$stage/partitions.csv"
[[ -n "$stm32_elf" ]] && cp "$stm32_elf" "$stage/librekey-stm32f411.elf"
[[ -n "$rp_elf" ]] && cp "$rp_elf" "$stage/librekey-rp2040.elf"
cp README.md "$stage/README.md"
for doc in architecture.md ch32v203.md esp32c3.md stm32f411.md rp2040.md; do
    [[ -f "docs/$doc" ]] && cp "docs/$doc" "$stage/docs/$doc"
done

# --- CH32V203: ELF -> flat flash image (.bin) + Intel HEX (.hex) -------------
# Use a system llvm-objcopy if present, otherwise the rust-objcopy shipped with
# the active Rust toolchain (needs its libLLVM directory on the library path).
objcopy=""
for cand in llvm-objcopy rust-objcopy; do
    if command -v "$cand" >/dev/null 2>&1; then
        objcopy="$(command -v "$cand")"
        break
    fi
done
if [[ -z "$objcopy" ]]; then
    sysroot="$(rustc --print sysroot)"
    host="$(rustc -vV | sed -n 's/^host: //p')"
    cand="$sysroot/lib/rustlib/$host/bin/rust-objcopy"
    if [[ -x "$cand" ]]; then
        objcopy="$cand"
        export DYLD_FALLBACK_LIBRARY_PATH="$sysroot/lib${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}"
        export LD_LIBRARY_PATH="$sysroot/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
    fi
fi
if [[ -n "$objcopy" ]]; then
    if "$objcopy" -O binary "$ch32_elf" "$stage/librekey-ch32v203.bin" 2>/dev/null \
        && "$objcopy" -O ihex "$ch32_elf" "$stage/librekey-ch32v203.hex" 2>/dev/null; then
        echo "ch32: wrote librekey-ch32v203.bin + .hex via $objcopy"
    else
        rm -f "$stage/librekey-ch32v203.bin" "$stage/librekey-ch32v203.hex"
        echo "warning: objcopy could not convert $ch32_elf; skipping CH32 .bin/.hex" >&2
    fi
else
    echo "warning: no objcopy found; skipping CH32 .bin/.hex (ELF is still included)" >&2
fi

# --- ESP32-C3: merged flash image (bootloader + partitions + app) via espflash
if command -v espflash >/dev/null 2>&1; then
    if espflash save-image --chip esp32c3 --merge --partition-table "$partitions" \
        "$esp32_elf" "$stage/librekey-esp32c3-merged.bin"; then
        echo "esp32c3: wrote librekey-esp32c3-merged.bin via espflash"
    else
        rm -f "$stage/librekey-esp32c3-merged.bin"
        echo "warning: espflash save-image failed; skipping merged ESP32-C3 image" >&2
    fi
else
    echo "note: espflash not found; skipping merged ESP32-C3 image (ELF is still included)" >&2
    echo "      install with: cargo install espflash"
fi

# --- build metadata + sizes --------------------------------------------------
size_bin=""
if command -v llvm-size >/dev/null 2>&1; then
    size_bin="$(command -v llvm-size)"
elif [[ -x /Library/Developer/CommandLineTools/usr/bin/llvm-size ]]; then
    size_bin=/Library/Developer/CommandLineTools/usr/bin/llvm-size
fi

{
    echo "package: $name"
    echo "built: $(date -u +%Y-%m-%dT%H:%M:%SZ)"
    echo "commit: $(git rev-parse HEAD 2>/dev/null || echo unknown)"
    echo "dirty: $(if git diff --quiet --ignore-submodules HEAD 2>/dev/null; then echo no; else echo yes; fi)"
    echo "rustc: $(rustc --version)"
    echo "target: riscv32imc-unknown-none-elf"
    [[ -n "$stm32_elf" ]] && echo "target: thumbv7em-none-eabihf (STM32F411)"
    [[ -n "$rp_elf" ]] && echo "target: thumbv6m-none-eabi (RP2040)"
    echo
    echo "files:"
    for f in librekey-ch32v203.elf librekey-ch32v203.bin librekey-ch32v203.hex \
             librekey-esp32c3.elf librekey-esp32c3-merged.bin \
             librekey-stm32f411.elf librekey-rp2040.elf; do
        if [[ -f "$stage/$f" ]]; then
            printf "  %-32s %s bytes\n" "$f" "$(wc -c < "$stage/$f" | tr -d ' ')"
        fi
    done
    if [[ -n "$size_bin" ]]; then
        for elf in "$stage/librekey-ch32v203.elf" "$stage/librekey-esp32c3.elf" \
                   "$stage/librekey-stm32f411.elf" "$stage/librekey-rp2040.elf"; do
            [[ -f "$elf" ]] || continue
            echo
            echo "== $(basename "$elf") (llvm-size -A)"
            "$size_bin" -A "$elf"
        done
    fi
} > "$stage/BUILD-INFO.txt"

# --- checksums ---------------------------------------------------------------
(
    cd "$stage"
    files=()
    while IFS= read -r f; do
        files+=("$f")
    done < <(find . -type f ! -name SHA256SUMS | sed 's|^\./||' | LC_ALL=C sort)
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "${files[@]}" > SHA256SUMS
    else
        shasum -a 256 "${files[@]}" > SHA256SUMS
    fi
)

# --- archive -----------------------------------------------------------------
archive="$dist/$name.tar.gz"
rm -f "$archive"
COPYFILE_DISABLE=1 tar -czf "$archive" -C "$dist" "$name"

echo
echo "packaged: $archive"
ls -lh "$stage"
