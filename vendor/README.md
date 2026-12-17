# Vendored embassy crates (USB driver API shim)

The USB stack (`embassy-usb` + `embassy-usb-driver`) is pinned to the embassy
git revision `e867f1210417a95be666d965a3567b3b2bed3bb9`, whose driver trait uses
`EndpointConfig`, `EndpointInfo::max_burst` and `Endpoint::set_stall`.

`embassy-stm32` 0.6.0, `embassy-rp` 0.10.0 and `embassy-nrf` 0.11.0 on
crates.io were released against the older `embassy-usb-driver` 0.2.0 trait
signatures, and the embassy git revision's `embassy-stm32` pins the very large
`stm32-data-generated` git repository as its PAC source. To keep the ARM ports
buildable from the crates.io mirror without that clone, these crates are the
crates.io releases with a minimal USB-driver shim:

| Crate | Change |
| --- | --- |
| `embassy-usb-synopsys-otg` 0.3.3 | `Driver::{alloc_endpoint_in,out}` take `&EndpointConfig`; `EndpointInfo` gains `max_burst: 0`; `Endpoint::{set_stall,is_stalled}` added on top of the endpoint registers |
| `embassy-stm32` 0.6.0 | `usb::otg::Driver::{alloc_endpoint_in,out}` forward `&EndpointConfig` |
| `embassy-rp` 0.10.0 | `usb::Driver::{alloc_endpoint_in,out}` forward `&EndpointConfig`; `EndpointInfo::max_burst = 0`; `Endpoint::{set_stall,is_stalled}` via DPRAM endpoint control |
| `embassy-nrf` 0.11.0 | `usb::Driver::{alloc_endpoint_in,out}` take `&EndpointConfig` and expose `direction()` on the endpoint dir; `EndpointInfo::max_burst = 0`; `Endpoint::{set_stall,is_stalled}` via `tasks_ep0stall`/`epstall`/`halted`; optional `embassy-usb-synopsys-otg 0.4.0` dependency dropped (only nrf54lm20 uses it; not needed on nRF52840) |

All other files are untouched copies from the registry sources. The workspace
`[patch.crates-io]` table points the crates.io packages at these directories.
Upgrade/remove them once `embassy-usb` 0.6 (new API) is on crates.io together
with matching `embassy-stm32` / `embassy-rp` / `embassy-nrf` releases.
