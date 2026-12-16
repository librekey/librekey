# 开发进度

更新日期：2026-12-17（UTC+8）
设计依据：[`design-input-pin-ble.md`](design-input-pin-ble.md)

## 总览

| 阶段 | 状态 | 提交 | 说明 |
| --- | --- | --- | --- |
| 基础（core + CH32V203 固件） | ✅ 已完成 | `ff82af1` | host 35 项测试通过；固件 `cargo build --release` 通过（未上真实硬件） |
| P1：UI 接口重构 | ✅ 已完成（host + 固件单按键） | `ce782c2` | `Platform::set_prompt/poll_user`、`Prompt`/`UserEvent`、`UiModel`、`Pending` 带 origin(transport+cid) |
| P2：内置 PIN（LKS2） | ✅ 核心已完成；板级键盘/OLED 驱动待做 | `ce782c2` | SetFirst / Verify / Change 流程、重试与阻塞、`getInfo` 选项矩阵、clientPIN 拒绝；10 项新测试 |
| P3：传输拆分与 Router | ✅ 已完成 | `96cb74c` | `CtapHidLink` 独立 + `Authenticator` 引擎 outbox + `Router`（USB + BLE 链路）；4 项新测试 |
| P4a：BLE 公共层 | ✅ 已完成 | `91e3597` | `librekey-ble`：`BleBackend`、GATT 分片/重组、`BleSecurityPolicy`、伴生帧协议 + `AckTracker`；11 项新测试 |
| P4a：伴生 MCU 固件 + CH32V203 UART 接入 | ⏳ 未开始 | — | 需要 CH582/CH592 目标板与 SDK，见下文「下一步」 |
| P4b：BLE 内置后端（CH32V208 等） | ⏳ 未开始 | — | 需要选定芯片并封装其 BLE C SDK |
| P5：高级 UI（WYSIWYS、设置菜单、解绑 BLE） | ⏳ 未开始 | — | 依赖板级 OLED/键盘驱动 |

最新测试计数：core 14、host 25（flows 11 + ui_pin 10 + router 4）、ch32v203 10、librekey-ble 11，共 **60** 项，全部通过（`cargo test --workspace --offline`）。

## 各阶段完成内容

### P1 — 提示/事件 UI 接口（`ce782c2`）
* `platform.rs`：`Prompt { None, Touch{operation, rp_id, user_name, transport}, Pin{purpose, retries_left, min_len, max_len, transport} }`、`UserEvent { None, Confirm, Deny, Cancel, Pin(PinInput) }`、`PinBuffer`（63 字节上限，`Drop` 时 `write_volatile` 清零，Debug 不输出内容）、`PinInput`、`Platform { fill_random, set_prompt, poll_user }`。
* `ui.rs`：`render(&Prompt, UiProfile) -> UiView`，输出两行 21 字符 ASCII（`[USB] Register?` / RP ID、`[USB] Enter PIN` / `Tries left: 7`）、`LedMode`（SlowBlink=USB 触摸、FastBlink=BLE 触摸、Solid=PIN）与 `beep`；`UiProfile::LedOnly` 供无屏板。
* 引擎：`Pending` 始终绑定 `Origin { cid, transport }`；进入/切换/结束等待时分别 `set_prompt`，`Confirm`/`Deny`/`Cancel`/`Pin` 事件驱动状态机；30 s 超时 → `USER_ACTION_TIMEOUT`，100 ms keepalive；连续 3 次 `Deny` 进入 1 s 冷却（按传输独立计数，冷却期内忽略 `Confirm`）。
* host `HostPlatform`：记录 `RecordedPrompt` 与历史、脚本化事件队列（`push_confirm/deny/cancel/pin/pin_cancel`），`auto_present` 只自动确认触摸，不自动填 PIN。
* 固件 `BoardPlatform`：短按 PA0 → `Confirm`（边沿触发，需松开），按住 ≥1.5 s → `Deny`；PIN 提示当前忽略（无键盘）。

### P2 — 内置 PIN 与 LKS2（`ce782c2`）
* 状态快照 magic 升级为 `LKS2`，字段 `uv_mode`（0=clientPIN，1=内置 PIN）；`reset` 清凭据/PIN/重试但保留 `uv_mode`。
* `Authenticator::set_uv_mode(bool)` 持久化切换；`start_change_pin(now)` + `take_change_pin_result()` 为本地菜单提供改 PIN 流程（`ChangeOld → ChangeNew → ChangeNewConfirm`）。
* 内置模式（`uv_mode=1`）：
  * `getInfo` options：`uv=true`、`clientPin=false`；`authenticatorClientPIN` → `UNSUPPORTED_OPTION`。
  * `uv:true` 且无 `pinUvAuthParam`：未设 PIN → 首次设置（`SetFirst` + `ConfirmNew`，不一致重新开始且不扣次数）；已设 → `Verify`；`pin_retries==0` → 立即 `PIN_BLOCKED` 且不发提示。
  * 校验成功重置重试（持久化）→ 进入触摸确认（`up:true`）或 `up:false` 时直接完成；校验失败扣 1 次并持久化，单次返回 `PIN_INVALID`，归零返回 `PIN_BLOCKED`；取消 → `KEEPALIVE_CANCEL`；长度不在 4..=63 → `PIN_POLICY_VIOLATION`（不扣次数）。
  * PIN 输入与 clientPIN 共用同一 `pin_hash` / `pin_retries`；任何 PIN 变更清空 `pin_token`。

### P3 — CTAPHID 链路层与 Router（`96cb74c`）
* 新 `router.rs`：
  * `CtapHidLink`：每传输独立的通道表（4 个）、分片重组、发送缓冲；本地应答 `INIT`/`PING`，校验通道/长度/序号并回 `INVALID_CHANNEL`/`INVALID_LEN`/`INVALID_SEQ`；完整消息以 `Inbound` 交给引擎。
  * `Router<S,P>`：持有唯一 `Authenticator` 引擎 + `[USB, BLE]` 两条链路；`on_report(transport, report, now)`、`next_packet(transport, out)`、`tick(now)`；把引擎 outbox 的每条出站消息（带 `Origin.transport`）送回来源链路，链路忙时回队。
* 引擎 `Authenticator`：移除全部 CTAPHID 帧处理；新增 `handle_message(transport, cid, cmd, payload, now)`、`OutMsg` 与 3 槽 outbox；`CANCEL` 仅在与 pending 相同的 transport+cid 上生效，跨传输 `CANCEL` 忽略；pending 期间另一传输的 CTAP2 命令返回 `OPERATION_PENDING`。
* 固件与 host `VirtualAuthenticator` 改走 `Router`；host 新增 `init_on/transact_on/ctap2_on/send_message_on/pump_on` 以驱动 BLE 链路。
* 测试（`crates/librekey-host/tests/router.rs`）：通道隔离与 PING、跨传输 busy、跨传输 CANCEL 不生效、延迟响应回到来源传输、BLE WINK。

### P4a — `librekey-ble` 公共层（`91e3597`）
新 crate `crates/librekey-ble`（`no_std`、无 alloc、无依赖，`Cargo.lock` 无新增第三方包）：
* `backend.rs`：`BleBackend` trait（`send_report`、`poll_report`、`poll_control`、`set_discoverable`、`pairing_io`、`unbind_all`）、`BleError`、`BleControl`、`PairingIo`。
* `packet.rs`：`BleReportSplitter` / `BleReportAssembler`，按 ATT MTU（23/24/30/67/185/247/517）分片与重组 64 字节 CTAPHID 报告；溢出报错并丢弃半包。
* `policy.rs`：`BleSecurityPolicy` —— 60 s 发现窗口（默认不广播、连接/配对完成/过期自动关闭）；仅 `bonded && encrypted && !pairing` 允许 CTAPHID；`DisplayYesNo` 板走 Numeric Comparison、`KeyboardOnly` 板走 Passkey Entry、能力不匹配或锁定期间返回 `Reject`（不降级到 Just Works）；3 次配对失败锁定 30 s；8 个绑定槽；`on_reset()` 清空绑定并停广播。
* `frame.rs`：伴生帧 `[SOF 0xA5 0x5A][type][len u16 LE][seq u16 LE][payload≤64][crc16]`（CRC16/CCITT-FALSE，覆盖 type..payload），11 种帧类型（`DATA_TO_BLE/DATA_FROM_BLE/ACK/NAK/HEARTBEAT/DISCOVERABLE/PAIRING_IO/PAIRING_EVENT/SECURITY_STATE/UNBIND_ALL/UNBIND`）；`FrameEncoder`（`Frame::encode`）+ 增量 `FrameDecoder`（垃圾字节重同步、坏 CRC 丢弃、超长长度报错）；`AckTracker`（单帧停等、300 ms 重传最多 3 次后判死、1 s 心跳、3 s 收包超时判死）。

## 资源占用（CH32V203RBT6，release）

`cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf --offline` 产物 `librekey-ch32v203`：

| 区段 | 大小 (B) |
| --- | --- |
| `.vector_table` | 1356 |
| `.text` | 94934 |
| `.rodata` | 2020 |
| `.data` | 32 |
| 代码区合计 | **98342**（上限 114688，余量 ~16 KiB） |
| `.bss` | 13400 |

相比 P1 前（95250 B / .bss 8976 B）增加约 3 KiB 代码、4.4 KiB RAM：双 CTAPHID 链路（每链路 rx 1 KiB + tx 768 B）、引擎 3 槽 outbox、pending 增加 `PinBuffer` 与 MAC/用户显示缓冲。64 KiB 的 C8T6 仍放不下。

## 复现命令

```sh
cargo test --workspace --offline
cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf --offline
```

## 下一步

1. **P4a 伴生后端落地（硬件）**：在 CH582/CH592 上实现伴生固件（FIDO BLE GATT 服务 + LE Secure Connections + 绑定 Flash + `frame.rs` 协议与 `AckTracker`）—— 与主控共用同一帧格式；主控侧在 `chips/ch32v203` 实现 `CompanionBle`（USART1 RX/TX 中断 + `FrameDecoder` + `BleReportAssembler` + `BleBackend`），固件接入第二个链路并用 `Router::on_report(TransportId::Ble, ..)` / `next_packet(TransportId::Ble, ..)` 驱动。需要先确定伴生芯片选型与 UART 引脚/波特率。
2. **P4b 内置后端**：新增 `chips/ch32v208`，用其 BLE C SDK 封装 `NativeBle: BleBackend`（GATT 回调、`SECURITY_STATE`、SMP 配对回调、独立绑定 Flash 区），复用 `librekey-ble` 与 `Router`，core 不改。
3. **板级 UI**：3×4 矩阵键盘 + SSD1306 I2C 驱动，将 `set_prompt` 渲染到 `UiModel::render`、键盘填 `PinBuffer` 并产生 `UserEvent::Pin`；固件默认开内置 PIN 模式（`set_uv_mode(true)`）并提供长按进入改 PIN/解绑 BLE 菜单。
4. **真实硬件验证**：CH32V203RBT6 上验证 USB 枚举、WebAuthn 注册/登录、reset；P1/P2/P3 行为目前仅有 host 仿真测试，固件尚未上板。
5. **待决问题**（同设计文档）：FIDO BLE GATT UUID 对照官方规范；伴生 MCU 选型与物理层（UART/SPI）；参考板是否标配 OLED；内置 BLE 主控选型（CH32V208 优先）。
