# LibreKey recipes: build, test, package and flash.
#
#   just              list recipes
#   just build        build both release firmware ELFs
#   just test         host tests (protocol/core/BLE/store/board/UI)
#   just package      build + bundle dist/librekey-<version>-<rev>.tar.gz
#   just flash-ch32   flash CH32V203 via probe-rs (WCH-LinkE in RV mode)
#   just flash-esp32  flash + monitor ESP32-C3 via espflash
#
# Optional environment:
#   CARGO_FLAGS="--offline"   extra flags appended to every cargo invocation
#   BAUD=921600               ESP32-C3 flashing baud rate

set shell := ["bash", "-euo", "pipefail", "-c"]

version := `sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1`
revision := `git rev-parse --short HEAD 2>/dev/null || echo unknown`
target := "riscv32imc-unknown-none-elf"
outdir := "target/" + target + "/release"
dist := "dist"
pkg_name := "librekey-" + version + "-" + revision
ch32_elf := outdir + "/librekey-ch32v203"
esp32_elf := outdir + "/librekey-esp32c3"
ch32_chip := "CH32V203RBT6"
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
    if command -v rustup >/dev/null 2>&1 && rustup target list --installed 2>/dev/null | grep -qx "{{target}}"; then
        printf "  ok       %-16s %s\n" "target" "{{target}} installed"
    else
        printf "  missing  %-16s %s\n" "target" "rustup target add {{target}}"
        status=1
    fi
    check probe-rs "CH32V203 flashing (probe-rs run/download)" "cargo install probe-rs-tools --locked"
    check wlink "CH32V203 alternative flasher (WCH-LinkE)" "cargo install wlink"
    check espflash "ESP32-C3 flashing + merged image packaging" "cargo install espflash"
    echo
    echo "Recipes: just build | just test | just package | just flash-ch32 | just flash-esp32"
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

# Build both release firmware ELFs.
build: build-ch32 build-esp32

# Build the CH32V203 firmware.
build-ch32:
    cargo build -p librekey-fw-ch32v203 --release --target {{target}} {{cargo_flags}}

# Build the ESP32-C3 firmware.
build-esp32:
    cargo build -p librekey-fw-esp32c3 --release --target {{target}} {{cargo_flags}}

# Run host tests and build both firmwares.
ci: test build

# Show ELF section sizes (uses llvm-size when available).
size: build
    #!/usr/bin/env bash
    set -euo pipefail
    size_bin="$(command -v llvm-size || true)"
    if [[ -z "$size_bin" && -x /Library/Developer/CommandLineTools/usr/bin/llvm-size ]]; then
        size_bin=/Library/Developer/CommandLineTools/usr/bin/llvm-size
    fi
    if [[ -z "$size_bin" ]]; then
        echo "llvm-size not found; showing ELF file sizes instead:" >&2
        ls -lh "{{ch32_elf}}" "{{esp32_elf}}"
        exit 0
    fi
    for elf in "{{ch32_elf}}" "{{esp32_elf}}"; do
        echo "== $elf"
        "$size_bin" -A "$elf"
    done

# Build and package both firmwares into dist/librekey-<version>-<rev>.tar.gz.
package: build
    scripts/package.sh "{{dist}}" "{{pkg_name}}" "{{ch32_elf}}" "{{esp32_elf}}" "{{partitions}}"

# Package a prebuilt set of ELFs without rebuilding.
package-only:
    scripts/package.sh "{{dist}}" "{{pkg_name}}" "{{ch32_elf}}" "{{esp32_elf}}" "{{partitions}}"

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

# Remove build outputs and dist/.
clean:
    cargo clean
    rm -rf "{{dist}}"

# Remove only packaged artifacts in dist/.
clean-dist:
    rm -rf "{{dist}}"
