//! CLI for KDL board profiles:
//!   librekey-board-config list
//!   librekey-board-config check
//!   librekey-board-config field <profile> <field>

use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use librekey_board_config::{boards_dir_default, field_value, load_all, load_profile};

const HELP: &str = "\
librekey-board-config — KDL board profile inspector

USAGE:
    librekey-board-config list
    librekey-board-config check
    librekey-board-config field <profile> <field>

ENV:
    LIBREKEY_BOARDS_DIR   directory containing *.kdl (default: ./boards)

FIELDS:
    id, name, chip, chip-name, target, feature, flash.size, flash.mode,
    flash.has-uart-bridge, console.usb.dp, console.usb.dm,
    console.uart0.tx, console.uart0.rx, console.uart0.baud,
    button.<name>.pin, button.<name>.active, leds.count, led.<role>.pin
    (e.g. led.status.pin, led.heartbeat.pin, led.ble-status.pin),
    storage.partition, storage.credential-bytes, storage.bond-bytes,
    pairing.io, transports.ble, transports.usb-hid";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() || args[0] == "-h" || args[0] == "--help" {
        println!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let dir: PathBuf = boards_dir_default();
    let result = match args[0].as_str() {
        "list" => load_all(&dir).map(|all| {
            for b in all {
                println!("{}\t{}\t{}", b.id, b.chip, b.name);
            }
        }),
        "check" => load_all(&dir).map(|all| {
            println!("{} board profile(s) OK ({})", all.len(), dir.display());
        }),
        "field" => {
            if args.len() != 3 {
                eprintln!("error: field requires <profile> <field>\n\n{HELP}");
                return ExitCode::from(2);
            }
            load_profile(&dir, &args[1])
                .and_then(|b| field_value(&b, &args[2]))
                .map(|v| println!("{v}"))
        }
        other => {
            eprintln!("error: unknown command `{other}`\n\n{HELP}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
