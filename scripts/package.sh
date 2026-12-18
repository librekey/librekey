#!/usr/bin/env bash
# Build a distributable LibreKey firmware bundle from already-built ELFs.
#
# Usage: scripts/package.sh <dist-dir> <package-name> <ch32-elf> <esp32-c3-elf> <partitions-csv> [<stm32-elf> <rp-elf>] [<esp32-chip>=<elf> ...]
#   e.g. ... "esp32c2=target/.../librekey-esp32c2" "esp32c6=target/.../librekey-esp32c6"
# Output: <dist-dir>/<package-name>/... and <dist-dir>/<package-name>.tar.gz
set -euo pipefail

if [[ $# -lt 5 ]]; then
    echo "usage: $0 <dist-dir> <package-name> <ch32-elf> <esp32-c3-elf> <partitions-csv> [<stm32-elf> <rp-elf>] [<esp32-chip>=<elf> ...]" >&2
    exit 2
fi

dist="$1"
name="$2"
ch32_elf="$3"
esp32_elf="$4"
partitions="$5"
stm32_elf="${6:-}"
rp_elf="${7:-}"
shift $(( $# < 7 ? $# : 7 ))
extra_chips=()
extra_elfs=()
for spec in "$@"; do
    chip="${spec%%=*}"
    elf="${spec#*=}"
    if [[ "$spec" != *=* || -z "$elf" ]]; then
        echo "error: expected <esp32-chip>=<elf>, got: $spec" >&2
        exit 2
    fi
    case "$chip" in
        esp32c2|esp32c5|esp32c6|esp32c61|esp32h2|esp32s3|esp32p4|rp2350|ch32v208|ch32v307|nrf52840) ;;
        *) echo "error: unsupported chip in package args: $chip" >&2; exit 2 ;;
    esac
    extra_chips+=("$chip")
    extra_elfs+=("$elf")
done

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$root"

# Resolve the KDL board profile for a chip (same overrides as the justfile:
# ESP32C3_BOARD, ESP32C6_BOARD, ...; defaults: C3 -> LuatOS, others -> devkit).
chip_board() {
    local chip="$1"
    local upper var default_board
    upper="$(printf '%s' "$chip" | tr '[:lower:]' '[:upper:]')"
    var="${upper}_BOARD"
    if [[ "$chip" == "esp32c3" ]]; then
        default_board="luatos-core-esp32c3"
    else
        default_board="${chip}-devkit"
    fi
    printf '%s' "${!var:-$default_board}"
}

board_field() {
    cargo run --quiet -p librekey-board-config -- field "$1" "$2"
}

inputs=("$ch32_elf" "$esp32_elf" "$partitions")
[[ -n "$stm32_elf" ]] && inputs+=("$stm32_elf")
[[ -n "$rp_elf" ]] && inputs+=("$rp_elf")
# `${arr[@]+"${arr[@]}"}` keeps an empty array silent under `set -u` on bash 3.2
# (macOS /bin/bash), where "${arr[@]}" of an empty array is an unbound variable.
inputs+=(${extra_elfs[@]+"${extra_elfs[@]}"})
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
for i in ${!extra_chips[@]+"${!extra_chips[@]}"}; do
    cp "${extra_elfs[$i]}" "$stage/librekey-${extra_chips[$i]}.elf"
done
cp README.md "$stage/README.md"
for doc in architecture.md ch32v203.md ch32v208.md ch32v307.md esp32.md stm32f411.md rp2040.md nrf52840.md; do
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

# --- ESP32 RISC-V family: merged flash image (bootloader + partitions + app)
# via espflash, one merged image per built chip (ESP32-C3 is the default,
# other chips come from the optional <chip>=<elf> pairs).
esp32_chips=(esp32c3)
esp32_elfs=("$esp32_elf")
esp32_chips+=(${extra_chips[@]+"${extra_chips[@]}"})
esp32_elfs+=(${extra_elfs[@]+"${extra_elfs[@]}"})
if command -v espflash >/dev/null 2>&1; then
    for i in "${!esp32_chips[@]}"; do
        chip="${esp32_chips[$i]}"
        elf="${esp32_elfs[$i]}"
        case "$chip" in
            esp32c2|esp32c3|esp32c5|esp32c6|esp32c61|esp32h2|esp32s3) ;;
            *) continue ;;
        esac
        merged="$stage/librekey-$chip-merged.bin"
        board="$(chip_board "$chip")"
        mode="$(board_field "$board" flash.mode)"
        flash_mode=()
        if [[ -n "$mode" && "$mode" != "default" ]]; then
            flash_mode=(--flash-mode "$mode")
        fi
        if espflash save-image --chip "$chip" ${flash_mode[@]+"${flash_mode[@]}"} --merge --partition-table "$partitions" \
            "$elf" "$merged"; then
            echo "$chip: wrote $(basename "$merged") via espflash"
        else
            rm -f "$merged"
            echo "warning: espflash save-image failed for $chip; skipping merged $chip image" >&2
        fi
    done
    # ESP32-P4 uses its own partition table (16 KiB storage partition).
    if [[ -f "$stage/librekey-esp32p4.elf" ]]; then
        if espflash save-image --chip esp32p4 --merge --partition-table firmware/esp32p4/partitions.csv \
            "$stage/librekey-esp32p4.elf" "$stage/librekey-esp32p4-merged.bin"; then
            echo "esp32p4: wrote librekey-esp32p4-merged.bin via espflash"
        else
            rm -f "$stage/librekey-esp32p4-merged.bin"
            echo "warning: espflash save-image failed for esp32p4; skipping merged esp32p4 image" >&2
        fi
    fi
else
    echo "note: espflash not found; skipping merged ESP32 images (ELFs are still included)" >&2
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
    echo "target: riscv32imc-unknown-none-elf (CH32V203, CH32V208, ESP32-C2/C3)"
    echo "target: riscv32imac-unknown-none-elf (ESP32-C5/C6/C61/H2)"
    echo "target: xtensa-esp32s3-none-elf (ESP32-S3)"
    echo "target: riscv32imafc-unknown-none-elf (ESP32-P4, CH32V307)"
    [[ -n "$stm32_elf" ]] && echo "target: thumbv7em-none-eabihf (STM32F411, nRF52840)"
    [[ -n "$rp_elf" ]] && echo "target: thumbv6m-none-eabi (RP2040)"
    echo "target: thumbv8m.main-none-eabihf (RP2350)"
    echo
    echo "files:"
    while IFS= read -r f; do
        printf "  %-36s %s bytes\n" "$f" "$(wc -c < "$stage/$f" | tr -d ' ')"
    done < <(cd "$stage" && find . -maxdepth 1 -type f \( -name '*.elf' -o -name '*.bin' -o -name '*.hex' \) | sed 's|^\./||' | LC_ALL=C sort)
    if [[ -n "$size_bin" ]]; then
        while IFS= read -r rel; do
            elf="$stage/$rel"
            echo
            echo "== $rel (llvm-size -A)"
            "$size_bin" -A "$elf"
        done < <(cd "$stage" && find . -maxdepth 1 -type f -name '*.elf' | sed 's|^\./||' | LC_ALL=C sort)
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
