# LibreKey recipes: build, test, package and flash.
#
#   just              list recipes
#   just build        build both RISC-V release firmware ELFs
#   just build-all    build all four firmwares (CH32V203, ESP32-C3, STM32F411, RP2040)
#   just build-stm32  build the STM32F411 (ARM Cortex-M4F) firmware
#   just build-rp     build the RP2040 (ARM Cortex-M0+) firmware
#   just test         host tests (protocol/core/BLE/store/board/UI)
#   just package      build + bundle dist/librekey-<version>-<rev>.tar.gz
#   just flash-ch32   flash CH32V203 via probe-rs (WCH-LinkE in RV mode)
#   just flash-esp32  flash + monitor ESP32-C3 via espflash
#   just flash-stm32  flash STM32F411 via probe-rs (ST-Link/SWD)
#   just flash-rp     flash RP2040 via probe-rs (SWD)
#
# Optional environment:
#   CARGO_FLAGS="--offline"   extra flags appended to every cargo invocation
#   BAUD=921600               ESP32-C3 flashing baud rate

set shell := ["bash", "-euo", "pipefail", "-c"]

version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1`
revision := `git rev-parse --short HEAD 2>/dev/null || echo unknown`
target := "riscv32imc-unknown-none-elf"
arm_stm32_target := "thumbv7em-none-eabihf"
arm_rp_target := "thumbv6m-none-eabi"
outdir := "target/" + target + "/release"
stm32_outdir := "target/" + arm_stm32_target + "/release"
rp_outdir := "target/" + arm_rp_target + "/release"
dist := "dist"
pkg_name := "librekey-" + version + "-" + revision
ch32_elf := outdir + "/librekey-ch32v203"
esp32_elf := outdir + "/librekey-esp32c3"
stm32_elf := stm32_outdir + "/librekey-stm32f411"
rp_elf := rp_outdir + "/librekey-rp2040"
ch32_chip := "CH32V203RBT6"
stm32_chip := "STM32F411CEUx"
rp_chip := "RP2040"
partitions := "firmware/esp32c3/partitions.csv"
cargo_flags := env_var_or_default("CARGO_FLAGS", "")
baud := env_var_or_default("BAUD", "")

# List available recipes.
default:
    @just --list

# Check Rust target and flashing/packaging tools.
doctor:
    #!/usr/bin/env bash
    set -uo pipefail
    status=0
    check() {
        if command -v "$1" >/dev/null 2>&1; then
            printf "  ok       %-16s %s\n" "$1" "$2"
        else
            printf "  missing  %-16s %s\n" "$1" "$3"
            status=1
        fi
    }
    echo "LibreKey toolchain check"
    check cargo "cargo present" "install Rust"
    check rustc "rustc present" "install Rust"
    for t in "{{target}}" "{{arm_stm32_target}}" "{{arm_rp_target}}"; do
        if command -v rustup >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -qx "$t"; then
            printf "  ok       %-16s %s\n" "target" "$t installed"
        else
            printf "  missing  %-16s %s\n" "target" "rustup target add $t"
            status=1
        fi
    done
    check probe-rs "CH32V203 flashing (probe-rs run/download)" "cargo install probe-rs-tools --locked"
    check wlink "CH32V203 alternative flasher (WCH-LinkE)" "cargo install wlink"
    check espflash "ESP32-C3 flashing + merged image packaging" "cargo install espflash"
    echo
    echo "Recipes: just build | just build-all | just test | just package | just flash-ch32 | just flash-esp32 | just flash-stm32 | just flash-rp"
    exit $status

# Host tests (the ESP32-C3 firmware is RISC-V no_main and excluded).
test:
    cargo test --workspace --exclude librekey-fw-esp32c3 {{cargo_flags}}

# Render KDL schematics (docs/schematics/*.kdl) to SVG + PNG.
schematics:
    cargo run --quiet -p librekey-schematic -- render docs/schematics/*.kdl --out-dir docs/schematics {{cargo_flags}}

# Render the architecture overview in every built-in style (docs/schematics/styles).
schematics-styles:
    cargo run --quiet -p librekey-schematic -- render docs/schematics/architecture-overview.kdl --themes all --out-dir docs/schematics/styles {{cargo_flags}}
    cargo run --quiet -p librekey-schematic -- render docs/schematics/ch32v203-ref-schematic.kdl --themes pinout,sketch,pixel --out-dir docs/schematics/styles {{cargo_flags}}

# Quick check of the ESP32-C3 chip layer.
check-esp32:
    cargo check -p librekey-esp32c3 --target {{target}} {{cargo_flags}}

# Build both RISC-V release firmware ELFs.
build: build-ch32 build-esp32

# Build every firmware ELF (RISC-V + ARM ports).
build-all: build build-stm32 build-rp

# Build the STM32F411 (ARM Cortex-M4F) firmware.
build-stm32:
    cargo build -p librekey-fw-stm32f411 --release --target {{arm_stm32_target}} {{cargo_flags}}

# Build the RP2040 (ARM Cortex-M0+) firmware.
build-rp:
    cargo build -p librekey-fw-rp2040 --release --target {{arm_rp_target}} {{cargo_flags}}

# Build the CH32V203 firmware.
build-ch32:
    cargo build -p librekey-fw-ch32v203 --release --target {{target}} {{cargo_flags}}

# Build the ESP32-C3 firmware.
build-esp32:
    cargo build -p librekey-fw-esp32c3 --release --target {{target}} {{cargo_flags}}

# Run host tests and build all four firmwares.
ci: test build-all

# Show ELF section sizes (uses llvm-size when available).
size: build-all
    #!/usr/bin/env bash
    set -euo pipefail
    size_bin="$(command -v llvm-size || true)"
    if [[ -z "$size_bin" && -x /Library/Developer/CommandLineTools/usr/bin/llvm-size ]]; then
        size_bin=/Library/Developer/CommandLineTools/usr/bin/llvm-size
    fi
    if [[ -z "$size_bin" ]]; then
        echo "llvm-size not found; showing ELF file sizes instead:" >&2
        ls -lh "{{ch32_elf}}" "{{esp32_elf}}" "{{stm32_elf}}" "{{rp_elf}}"
        exit 0
    fi
    for elf in "{{ch32_elf}}" "{{esp32_elf}}" "{{stm32_elf}}" "{{rp_elf}}"; do
        echo "== $elf"
        "$size_bin" -A "$elf"
    done

# Build and package all four firmwares into dist/librekey-<version>-<rev>.tar.gz.
package: build-all
    scripts/package.sh "{{dist}}" "{{pkg_name}}" "{{ch32_elf}}" "{{esp32_elf}}" "{{partitions}}" "{{stm32_elf}}" "{{rp_elf}}"

# Package a prebuilt set of ELFs without rebuilding.
package-only:
    scripts/package.sh "{{dist}}" "{{pkg_name}}" "{{ch32_elf}}" "{{esp32_elf}}" "{{partitions}}" "{{stm32_elf}}" "{{rp_elf}}"

# Flash CH32V203 with probe-rs (WCH-LinkE in RV mode), then reset.
flash-ch32: build-ch32
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        echo "Or try 'just flash-ch32-wlink' with the ch32-rs wlink tool." >&2
        exit 1
    fi
    probe-rs download --chip {{ch32_chip}} "{{ch32_elf}}"
    probe-rs reset --chip {{ch32_chip}}

# Flash CH32V203 with ch32-rs wlink (WCH-LinkE, RV mode).
flash-ch32-wlink: build-ch32
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v wlink >/dev/null 2>&1; then
        echo "wlink not found. Install with: cargo install wlink" >&2
        exit 1
    fi
    exec wlink flash "{{ch32_elf}}"

# Flash + monitor ESP32-C3 via espflash (optional port: just flash-esp32 /dev/tty.usbmodem1101).
flash-esp32 port='': build-esp32
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v espflash >/dev/null 2>&1; then
        echo "espflash not found. Install with: cargo install espflash" >&2
        exit 1
    fi
    args=(flash --monitor --partition-table "{{partitions}}")
    if [[ -n "{{port}}" ]]; then args+=(-p "{{port}}"); fi
    if [[ -n "{{baud}}" ]]; then args+=(--baud "{{baud}}"); fi
    exec espflash "${args[@]}" "{{esp32_elf}}"

# Attach the ESP32-C3 serial monitor (optional port).
monitor-esp32 port='':
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v espflash >/dev/null 2>&1; then
        echo "espflash not found. Install with: cargo install espflash" >&2
        exit 1
    fi
    args=(monitor)
    if [[ -n "{{port}}" ]]; then args+=(-p "{{port}}"); fi
    exec espflash "${args[@]}"


# Flash STM32F411 (Black Pill) with probe-rs over ST-Link/SWD.
flash-stm32: build-stm32
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        exit 1
    fi
    probe-rs download --chip {{stm32_chip}} "{{stm32_elf}}"
    probe-rs reset --chip {{stm32_chip}}

# Flash RP2040 (Raspberry Pi Pico) with probe-rs over SWD.
flash-rp: build-rp
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        exit 1
    fi
    probe-rs download --chip {{rp_chip}} "{{rp_elf}}"
    probe-rs reset --chip {{rp_chip}}

# Remove build outputs and dist/.
clean:
    cargo clean
    rm -rf "{{dist}}"

# Remove only packaged artifacts in dist/.
clean-dist:
    rm -rf "{{dist}}"
