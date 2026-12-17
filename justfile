# LibreKey recipes: build, test, package and flash.
#
#   just              list recipes
#   just build        build the CH32V203 + ESP32-C3 release firmware ELFs
#   just build-all    build all fifteen firmwares (CH32V203/CH32V208/CH32V307, ESP32-C2/C3/C5/C6/C61/H2/S3/P4, STM32F411, RP2040, RP2350, nRF52840)
#   just build-esp32-all  build every ESP32 BLE firmware (RISC-V C2/C3/C5/C6/C61/H2 + Xtensa S3)
#   just build-stm32  build the STM32F411 (ARM Cortex-M4F) firmware
#   just build-rp     build the RP2040 (ARM Cortex-M0+) firmware
#   just build-rp2350 build the RP2350 (ARM Cortex-M33) firmware
#   just build-ch32v208 build the CH32V208 (RISC-V, USB HID) firmware
#   just build-ch32v307 build the CH32V307 (RV32IMAFC, USB OTG FS HID, TRNG) firmware
#   just build-nrf52840 build the nRF52840 (ARM Cortex-M4F, USB HID, hardware RNG) firmware
#   just build-esp32s3 build the ESP32-S3 (Xtensa LX7, BLE) firmware (requires `espup install`, uses `cargo +esp`)
#   just build-esp32p4 build the ESP32-P4 (USB HID) firmware
#   just test         host tests (protocol/core/BLE/store/board/UI)
#   just package      build + bundle dist/librekey-<version>-<rev>.tar.gz
#   just flash-ch32   flash CH32V203 via probe-rs (WCH-LinkE in RV mode)
#   just flash-esp32  flash + monitor ESP32-C3 via espflash
#   just flash-esp32-chip esp32c6 [port]   flash + monitor another ESP32 RISC-V chip
#   just flash-stm32  flash STM32F411 via probe-rs (ST-Link/SWD)
#   just flash-rp     flash RP2040 via probe-rs (SWD)
#   just pcbcraft-bridge  start the PCBCraft MCP bridge (http://127.0.0.1:8787/mcp)
#
# Optional environment:
#   CARGO_FLAGS="--offline"   extra flags appended to every cargo invocation
#   BAUD=921600               ESP32 flashing baud rate
#   MONITOR=0                 flash ESP32 without opening the serial monitor
#   ESP32C3_BOARD=...         C3 board profile (default: luatos-core-esp32c3)
#   ESP32C2_BOARD=... etc.    other chip board profile (default: <chip>-devkit)
#   ESP32S3_BOARD=...         S3 board profile (default: esp32s3-devkit)
#
# Board hardware (chip, target, flash size/mode, console/BOOT/LED pins,
# storage, pairing) is described by KDL profiles in boards/*.kdl and queried
# through `librekey-board-config`. LuatOS CORE-ESP32-C3 sets flash mode "dio"
# (GPIO12/13 are LEDs, not flash IO pins); its console is mirrored to USB
# Serial/JTAG and UART0 GPIO21/20 (CH343 bridge).

set shell := ["bash", "-euo", "pipefail", "-c"]

version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1`
revision := `git rev-parse --short HEAD 2>/dev/null || echo unknown`
target := "riscv32imc-unknown-none-elf"
riscv_imac_target := "riscv32imac-unknown-none-elf"
riscv_imafc_target := "riscv32imafc-unknown-none-elf"
xtensa_esp32s3_target := "xtensa-esp32s3-none-elf"
arm_stm32_target := "thumbv7em-none-eabihf"
arm_rp_target := "thumbv6m-none-eabi"
arm_rp2350_target := "thumbv8m.main-none-eabihf"
outdir := "target/" + target + "/release"
imac_outdir := "target/" + riscv_imac_target + "/release"
imafc_outdir := "target/" + riscv_imafc_target + "/release"
xtensa_outdir := "target/" + xtensa_esp32s3_target + "/release"
stm32_outdir := "target/" + arm_stm32_target + "/release"
rp_outdir := "target/" + arm_rp_target + "/release"
rp2350_outdir := "target/" + arm_rp2350_target + "/release"
dist := "dist"
pkg_name := "librekey-" + version + "-" + revision
ch32_elf := outdir + "/librekey-ch32v203"
ch32v208_elf := outdir + "/librekey-ch32v208"
ch32v307_elf := imafc_outdir + "/librekey-ch32v307"
ch32v307_pn532_target_dir := "target/ch32v307-pn532"
ch32v307_pn532_elf := ch32v307_pn532_target_dir + "/" + riscv_imafc_target + "/release/librekey-ch32v307"
nrf52840_elf := stm32_outdir + "/librekey-nrf52840"
esp32_c2_elf := outdir + "/librekey-esp32c2"
esp32_elf := outdir + "/librekey-esp32c3"
esp32_c5_elf := imac_outdir + "/librekey-esp32c5"
esp32_c6_elf := imac_outdir + "/librekey-esp32c6"
esp32_c61_elf := imac_outdir + "/librekey-esp32c61"
esp32_h2_elf := imac_outdir + "/librekey-esp32h2"
esp32s3_elf := xtensa_outdir + "/librekey-esp32s3"
esp32p4_elf := imafc_outdir + "/librekey-esp32p4"
stm32_elf := stm32_outdir + "/librekey-stm32f411"
rp_elf := rp_outdir + "/librekey-rp2040"
rp2350_elf := rp2350_outdir + "/librekey-rp2350"
ch32_chip := "CH32V203RBT6"
ch32v208_chip := "CH32V208RBT6"
ch32v307_chip := "CH32V307VCT6"
nrf52840_chip := "nRF52840_xxAA"
stm32_chip := "STM32F411CEUx"
rp_chip := "RP2040"
partitions := "firmware/esp32/partitions.csv"
cargo_flags := env_var_or_default("CARGO_FLAGS", "")
baud := env_var_or_default("BAUD", "")
esp32_monitor := env_var_or_default("MONITOR", "1")
esp32c3_board := env_var_or_default("ESP32C3_BOARD", "luatos-core-esp32c3")
esp32c2_board := env_var_or_default("ESP32C2_BOARD", "esp32c2-devkit")
esp32c5_board := env_var_or_default("ESP32C5_BOARD", "esp32c5-devkit")
esp32c6_board := env_var_or_default("ESP32C6_BOARD", "esp32c6-devkit")
esp32c61_board := env_var_or_default("ESP32C61_BOARD", "esp32c61-devkit")
esp32h2_board := env_var_or_default("ESP32H2_BOARD", "esp32h2-devkit")
esp32s3_board := env_var_or_default("ESP32S3_BOARD", "esp32s3-devkit")
board_config := "cargo run --quiet -p librekey-board-config"
pcbcraft_bridge_dir := "../mcp/pcbcraft-mcp-bridge"
pcbcraft_port := env_var_or_default("PCBCRAFT_PORT", "62921")
pcbcraft_bridge_listen := env_var_or_default("PCBCRAFT_BRIDGE_LISTEN", "127.0.0.1:8787")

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
    for t in "{{target}}" "{{riscv_imac_target}}" "{{riscv_imafc_target}}" "{{arm_stm32_target}}" "{{arm_rp_target}}" "{{arm_rp2350_target}}"; do
        if command -v rustup >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -qx "$t"; then
            printf "  ok       %-16s %s\n" "target" "$t installed"
        else
            printf "  missing  %-24s %s\n" "target" "rustup target add $t"
            status=1
        fi
    done
    if command -v cargo >/dev/null 2>&1 && cargo +esp --version >/dev/null 2>&1; then
        printf "  ok       %-24s %s\n" "target" "{{xtensa_esp32s3_target}} installed (esp toolchain)"
    else
        printf "  missing  %-24s %s\n" "target" "{{xtensa_esp32s3_target}} (install espup, then run: espup install)"
        status=1
    fi
    check probe-rs "CH32V203 flashing (probe-rs run/download)" "cargo install probe-rs-tools --locked"
    check wlink "CH32V203 alternative flasher (WCH-LinkE)" "cargo install wlink"
    check espflash "ESP32 flashing + merged image packaging" "cargo install espflash"
    echo
    echo "Recipes: just build | just build-all | just test | just package | just boards | just board-check | just flash-ch32 | just flash-esp32 | just flash-esp32-chip | just flash-stm32 | just flash-rp"
    exit $status

# Host tests (the ESP32 firmware is RISC-V no_main and excluded).
test:
    cargo test --workspace --exclude librekey-fw-esp32 {{cargo_flags}}

# Render KDL schematics (docs/schematics/*.kdl) to SVG + PNG.
schematics:
    cargo run --quiet -p librekey-schematic -- render docs/schematics/*.kdl --out-dir docs/schematics {{cargo_flags}}

# Render the architecture overview in every built-in style (docs/schematics/styles).
schematics-styles:
    cargo run --quiet -p librekey-schematic -- render docs/schematics/architecture-overview.kdl --themes all --out-dir docs/schematics/styles {{cargo_flags}}
    cargo run --quiet -p librekey-schematic -- render docs/schematics/ch32v203-ref-schematic.kdl --themes pinout,sketch,pixel --out-dir docs/schematics/styles {{cargo_flags}}

# List and validate KDL board profiles in boards/*.kdl.
boards:
    cargo run --quiet -p librekey-board-config {{cargo_flags}} -- list

board-check:
    cargo run --quiet -p librekey-board-config {{cargo_flags}} -- check

# Print KDL fields for a board profile: just board-field luatos-core-esp32c3 flash.mode
board-field profile field:
    cargo run --quiet -p librekey-board-config {{cargo_flags}} -- field "{{profile}}" "{{field}}"

# Quick check of the ESP32 chip layer (ESP32-C3 default feature).
check-esp32:
    cargo check -p librekey-esp32 --target {{target}} {{cargo_flags}}

# Check every ESP32 BLE chip variant (RISC-V C2/C3/C5/C6/C61/H2 + Xtensa S3).
check-esp32-all:
    #!/usr/bin/env bash
    set -euo pipefail
    for chip in esp32c2 esp32c3; do
        cargo check -p librekey-esp32 --target "{{target}}" --no-default-features --features "$chip" {{cargo_flags}}
    done
    for chip in esp32c5 esp32c6 esp32c61 esp32h2; do
        cargo check -p librekey-esp32 --target "{{riscv_imac_target}}" --no-default-features --features "$chip" {{cargo_flags}}
    done
    if [[ -f "$HOME/export-esp.sh" ]]; then source "$HOME/export-esp.sh"; fi
    cargo +esp check -p librekey-esp32 --target "{{xtensa_esp32s3_target}}" \
        --no-default-features --features esp32s3 -Zbuild-std=core,alloc {{cargo_flags}}

# Build both RISC-V release firmware ELFs.
build: build-ch32 build-esp32

# Build every firmware ELF (RISC-V + ARM ports).
build-all: build build-esp32-all build-stm32 build-rp build-rp2350 build-esp32p4 build-ch32v208 build-ch32v307 build-nrf52840

# Build the STM32F411 (ARM Cortex-M4F) firmware.
build-stm32:
    cargo build -p librekey-fw-stm32f411 --release --target {{arm_stm32_target}} {{cargo_flags}}

# Build the RP2040 (ARM Cortex-M0+) firmware.
build-rp:
    cargo build -p librekey-fw-rp2040 --release --target {{arm_rp_target}} {{cargo_flags}}

# Build the RP2350 (ARM Cortex-M33) firmware.
build-rp2350:
    cargo build -p librekey-fw-rp2350 --release --target {{arm_rp2350_target}} {{cargo_flags}}

# Build the CH32V203 firmware.
build-ch32:
    cargo build -p librekey-fw-ch32v203 --release --target {{target}} {{cargo_flags}}

# Build the CH32V208 firmware (USB HID; BLE radio not driven yet).
build-ch32v208:
    cargo build -p librekey-fw-ch32v208 --release --target {{target}} {{cargo_flags}}

# Build the CH32V307 firmware (USB OTG FS HID + hardware TRNG).
build-ch32v307:
    cargo build -p librekey-fw-ch32v307 --release --target {{riscv_imafc_target}} {{cargo_flags}}

# Build the CH32V307 + PN532 NFC firmware (USB HID + PN532 on USART3 HSU).
build-ch32v307-pn532:
    cargo build -p librekey-fw-ch32v307 --release --target {{riscv_imafc_target}} --no-default-features --features ch32v307vct6,pn532 --target-dir {{ch32v307_pn532_target_dir}} {{cargo_flags}}

# Build the nRF52840 firmware (USB HID + hardware RNG).
build-nrf52840:
    cargo build -p librekey-fw-nrf52840 --release --target {{arm_stm32_target}} {{cargo_flags}}

# Build the ESP32-C3 firmware (default variant).
build-esp32: build-esp32c3

# Build every ESP32 BLE firmware (RISC-V C2/C3/C5/C6/C61/H2 + Xtensa S3).
build-esp32-all: build-esp32c2 build-esp32c3 build-esp32c5 build-esp32c6 build-esp32c61 build-esp32h2 build-esp32s3

# Build the ESP32-S3 (Xtensa LX7, BLE) firmware (KDL profile: esp32s3-devkit by default).
build-esp32s3:
    @just _esp32-build esp32s3 "{{esp32s3_board}}" "{{esp32s3_elf}}"

# Build the ESP32-P4 USB-HID firmware (riscv32imafc, dedicated USB OTG pins).
build-esp32p4:
    cargo build -p librekey-fw-esp32p4 --release --target {{riscv_imafc_target}} {{cargo_flags}}

# Build one ESP32 firmware ELF using the KDL board profile for chip/target/feature.
_esp32-build chip board dest:
    #!/usr/bin/env bash
    set -euo pipefail
    target="$({{board_config}} {{cargo_flags}} -- field "{{board}}" target)"
    feature="$({{board_config}} {{cargo_flags}} -- field "{{board}}" feature)"
    if [[ "$target" == xtensa-* ]]; then
        if [[ -f "$HOME/export-esp.sh" ]]; then
            # shellcheck disable=SC1091
            source "$HOME/export-esp.sh"
        fi
        # esp-rs Xtensa toolchains ship no precompiled libcore/liballoc for
        # xtensa targets, so build them from rust-src with build-std.
        cargo +esp build -p librekey-fw-esp32 --release --target "$target" \
            --no-default-features --features "{{chip}},$feature" \
            -Zbuild-std=core,alloc {{cargo_flags}}
    else
        cargo build -p librekey-fw-esp32 --release --target "$target" \
            --no-default-features --features "{{chip}},$feature" {{cargo_flags}}
    fi
    cp "target/$target/release/librekey-esp32" "{{dest}}"

# Build the ESP32-C2 firmware (KDL profile: esp32c2-devkit by default).
build-esp32c2:
    @just _esp32-build esp32c2 "{{esp32c2_board}}" "{{esp32_c2_elf}}"

# Build the ESP32-C3 firmware (KDL profile: luatos-core-esp32c3 by default).
build-esp32c3:
    @just _esp32-build esp32c3 "{{esp32c3_board}}" "{{esp32_elf}}"

# Build the ESP32-C5 firmware (KDL profile: esp32c5-devkit by default).
build-esp32c5:
    @just _esp32-build esp32c5 "{{esp32c5_board}}" "{{esp32_c5_elf}}"

# Build the ESP32-C6 firmware (KDL profile: esp32c6-devkit by default).
build-esp32c6:
    @just _esp32-build esp32c6 "{{esp32c6_board}}" "{{esp32_c6_elf}}"

# Build the ESP32-C61 firmware (KDL profile: esp32c61-devkit by default).
build-esp32c61:
    @just _esp32-build esp32c61 "{{esp32c61_board}}" "{{esp32_c61_elf}}"

# Build the ESP32-H2 firmware (KDL profile: esp32h2-devkit by default).
build-esp32h2:
    @just _esp32-build esp32h2 "{{esp32h2_board}}" "{{esp32_h2_elf}}"

# Run host tests and build all firmwares.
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
        ls -lh "{{ch32_elf}}" "{{ch32v208_elf}}" "{{ch32v307_elf}}" "{{nrf52840_elf}}" "{{esp32_c2_elf}}" "{{esp32_elf}}" "{{esp32_c5_elf}}" "{{esp32_c6_elf}}" "{{esp32_c61_elf}}" "{{esp32_h2_elf}}" "{{esp32s3_elf}}" "{{esp32p4_elf}}" "{{stm32_elf}}" "{{rp_elf}}" "{{rp2350_elf}}"
        exit 0
    fi
    for elf in "{{ch32_elf}}" "{{ch32v208_elf}}" "{{ch32v307_elf}}" "{{nrf52840_elf}}" "{{esp32_c2_elf}}" "{{esp32_elf}}" "{{esp32_c5_elf}}" "{{esp32_c6_elf}}" "{{esp32_c61_elf}}" "{{esp32_h2_elf}}" "{{esp32s3_elf}}" "{{esp32p4_elf}}" "{{stm32_elf}}" "{{rp_elf}}" "{{rp2350_elf}}"; do
        echo "== $elf"
        "$size_bin" -A "$elf"
    done

# Check the CH32V203 release image fits the 123392-byte code region.
check-size: build-ch32
    python3 scripts/check_ch32_size.py {{ch32_elf}} 123392

# Check the CH32V208 release image fits the 123392-byte code region.
check-size-ch32v208: build-ch32v208
    python3 scripts/check_ch32_size.py {{ch32v208_elf}} 123392

# Check the CH32V307 release image fits the 241664-byte code region (USR_1 - 20 KiB store).
check-size-ch32v307: build-ch32v307
    python3 scripts/check_ch32_size.py {{ch32v307_elf}} 241664

# Check the CH32V307 + PN532 release image fits the same code region.
check-size-ch32v307-pn532: build-ch32v307-pn532
    python3 scripts/check_ch32_size.py {{ch32v307_pn532_elf}} 241664

# Build and package all firmwares into dist/librekey-<version>-<rev>.tar.gz.
package: build-all
    scripts/package.sh "{{dist}}" "{{pkg_name}}" "{{ch32_elf}}" "{{esp32_elf}}" "{{partitions}}" "{{stm32_elf}}" "{{rp_elf}}" \
        "esp32c2={{esp32_c2_elf}}" "esp32c5={{esp32_c5_elf}}" "esp32c6={{esp32_c6_elf}}" "esp32c61={{esp32_c61_elf}}" "esp32h2={{esp32_h2_elf}}" \
        "rp2350={{rp2350_elf}}" "esp32s3={{esp32s3_elf}}" "esp32p4={{esp32p4_elf}}" \
        "ch32v208={{ch32v208_elf}}" "ch32v307={{ch32v307_elf}}" "nrf52840={{nrf52840_elf}}"

# Package a prebuilt set of ELFs without rebuilding.
package-only:
    scripts/package.sh "{{dist}}" "{{pkg_name}}" "{{ch32_elf}}" "{{esp32_elf}}" "{{partitions}}" "{{stm32_elf}}" "{{rp_elf}}" \
        "esp32c2={{esp32_c2_elf}}" "esp32c5={{esp32_c5_elf}}" "esp32c6={{esp32_c6_elf}}" "esp32c61={{esp32_c61_elf}}" "esp32h2={{esp32_h2_elf}}" \
        "rp2350={{rp2350_elf}}" "esp32s3={{esp32s3_elf}}" "esp32p4={{esp32p4_elf}}" \
        "ch32v208={{ch32v208_elf}}" "ch32v307={{ch32v307_elf}}" "nrf52840={{nrf52840_elf}}"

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

# Flash CH32V208 with probe-rs (WCH-LinkE in RV mode), then reset.
flash-ch32v208: build-ch32v208
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        exit 1
    fi
    probe-rs download --chip {{ch32v208_chip}} "{{ch32v208_elf}}"
    probe-rs reset --chip {{ch32v208_chip}}

# Flash CH32V307 with probe-rs (WCH-LinkE in RV mode), then reset.
flash-ch32v307: build-ch32v307
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        exit 1
    fi
    probe-rs download --chip {{ch32v307_chip}} "{{ch32v307_elf}}"
    probe-rs reset --chip {{ch32v307_chip}}

# Flash the CH32V307 + PN532 NFC firmware (same probe/board wiring).
flash-ch32v307-pn532: build-ch32v307-pn532
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        exit 1
    fi
    probe-rs download --chip {{ch32v307_chip}} "{{ch32v307_pn532_elf}}"
    probe-rs reset --chip {{ch32v307_chip}}

# Flash nRF52840 with probe-rs (SWD probe, e.g. CMSIS-DAP / J-Link), then reset.
flash-nrf52840: build-nrf52840
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v probe-rs >/dev/null 2>&1; then
        echo "probe-rs not found. Install with: cargo install probe-rs-tools --locked" >&2
        exit 1
    fi
    probe-rs download --chip {{nrf52840_chip}} "{{nrf52840_elf}}"
    probe-rs reset --chip {{nrf52840_chip}}

# Flash + monitor ESP32-C3 via espflash using the KDL board profile's flash
# mode (LuatOS CORE-ESP32-C3: "dio"). The CH343 port (/dev/cu.wchusbserial*)
# is auto-selected when no port is given and exactly one is present;
# MONITOR=0 flashes without opening the monitor.
# Optional port: just flash-esp32 /dev/cu.wchusbserialXXXX
flash-esp32 port='': build-esp32
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v espflash >/dev/null 2>&1; then
        echo "espflash not found. Install with: cargo install espflash" >&2
        exit 1
    fi
    board="{{esp32c3_board}}"
    flash_mode="$({{board_config}} {{cargo_flags}} -- field "$board" flash.mode)"
    args=(flash --chip esp32c3 --partition-table "{{partitions}}")
    if [[ -n "$flash_mode" && "$flash_mode" != "default" ]]; then
        args+=(--flash-mode "$flash_mode")
    fi
    if [[ "{{esp32_monitor}}" == "1" ]]; then args+=(--monitor); fi
    if [[ -n "{{port}}" ]]; then
        args+=(-p "{{port}}")
    else
        shopt -s nullglob
        ports=(/dev/cu.wchusbserial*)
        if [[ ${#ports[@]} -eq 1 ]]; then
            args+=(-p "${ports[0]}")
            echo "ESP32-C3 ($board): using LuatOS CH343 port ${ports[0]}" >&2
        fi
    fi
    if [[ -n "{{baud}}" ]]; then args+=(--baud "{{baud}}"); fi
    exec espflash "${args[@]}" "{{esp32_elf}}"

# Flash + monitor another ESP32 RISC-V chip: just flash-esp32-chip esp32c6 [port].
flash-esp32-chip chip port='': build-esp32-all
    #!/usr/bin/env bash
    set -euo pipefail
    if ! command -v espflash >/dev/null 2>&1; then
        echo "espflash not found. Install with: cargo install espflash" >&2
        exit 1
    fi
    case "{{chip}}" in
        esp32c2) elf="{{esp32_c2_elf}}"; board="{{esp32c2_board}}" ;;
        esp32c3) elf="{{esp32_elf}}"; board="{{esp32c3_board}}" ;;
        esp32c5) elf="{{esp32_c5_elf}}"; board="{{esp32c5_board}}" ;;
        esp32c6) elf="{{esp32_c6_elf}}"; board="{{esp32c6_board}}" ;;
        esp32c61) elf="{{esp32_c61_elf}}"; board="{{esp32c61_board}}" ;;
        esp32h2) elf="{{esp32_h2_elf}}"; board="{{esp32h2_board}}" ;;
        esp32s3) elf="{{esp32s3_elf}}"; board="{{esp32s3_board}}" ;;
        *) echo "unknown chip {{chip}} (expected esp32c2/c3/c5/c6/c61/h2/s3)" >&2; exit 2 ;;
    esac
    flash_mode="$({{board_config}} {{cargo_flags}} -- field "$board" flash.mode)"
    args=(flash --monitor --chip "{{chip}}" --partition-table "{{partitions}}")
    if [[ -n "$flash_mode" && "$flash_mode" != "default" ]]; then
        args+=(--flash-mode "$flash_mode")
    fi
    if [[ -n "{{port}}" ]]; then args+=(-p "{{port}}"); fi
    if [[ -n "{{baud}}" ]]; then args+=(--baud "{{baud}}"); fi
    exec espflash "${args[@]}" "$elf"

# Attach the ESP32 serial monitor (optional port).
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

# Start the PCBCraft MCP bridge (streamable HTTP at http://127.0.0.1:8787/mcp).
# Requires PCBCRAFT_CONTROL_TOKEN in the environment and PCBCraft open on PCBCRAFT_PORT.
pcbcraft-bridge:
    #!/usr/bin/env bash
    set -euo pipefail
    if [[ -z "${PCBCRAFT_CONTROL_TOKEN:-}" ]]; then
        echo "PCBCRAFT_CONTROL_TOKEN is not set; copy it from PCBCraft's live MCP config" >&2
        exit 1
    fi
    exec cargo run --release --manifest-path "{{pcbcraft_bridge_dir}}/Cargo.toml" -- \
        --port "{{pcbcraft_port}}" --listen "{{pcbcraft_bridge_listen}}"
