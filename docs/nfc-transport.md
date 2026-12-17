# NFC（ISO 7816-4 / CTAP2 over NFC）传输设计

更新日期：2026-12-17
当前状态：**协议层、`Router`/`librekey-core` 集成、PN532 驱动与 CH32V307 + PN532 扩展板均已落地**（`crates/librekey-nfc` 34 项测试、`crates/librekey-pn532` 14 项测试、host NFC 集成测试 4 项；尚未在真机上与手机 WebAuthn 联调）。

## 1. 协议要点（CTAP 2.2 §11.3）

NFC 传输不使用 CTAPHID 分片/通道，CTAP2 命令（命令字节 + CBOR）直接封装在 ISO 7816-4 APDU 中：

| 步骤/命令 | 字节格式 | 说明 |
| --- | --- | --- |
| FIDO2 AID | `A0 00 00 06 47 2F 00 01` | RID `0xA000000647` + PIX `0x2F0001` |
| Applet 选择 | `00 A4 04 00 08 <AID> 00` | 成功返回 `"FIDO_2_0"` + `9000`（仅 CTAP2；若兼容 CTAP1/U2F 则回 `"U2F_V2"`）。任何命令前必须先 SELECT |
| Applet 取消选择 | `80 12 01 00` | `NFCCTAP_CONTROL END CTAP_MSG`；之后 CTAP 命令被忽略（本实现回 `6985`），直到下一次 SELECT |
| CTAP 消息 | `80 10 P1 00 <Lc> <CTAP 命令 + CBOR> [Le]` | P1 `0x80` 表示客户端支持 `9100` / `NFCCTAP_GETRESPONSE`；`0x7F` 为 RFU 必须为 0；P2 必须为 0 |
| 成功响应 | `CTAP status || response data` + `9000` | CTAP2 错误码位于数据首字节，ISO 层仍为 `9000` |
| 状态更新 | `<status data>` + `9100` | 仅在 P1 bit7 置位时使用；客户端收到后立即发 `NFCCTAP_GETRESPONSE` |
| 轮询响应 | `80 11 00 00 [Le]` | `NFCCTAP_GETRESPONSE`：处理中返回 `9100`，完成返回数据 + `9000`，或 ISO 错误字 |
| 命令 chaining | 非末块 `90 10 00 00 <Lc> <payload>` × N，末块 `80 10 P1 00 <Lc> <payload> [Le]` | 短 APDU 请求超过 255 字节时使用；每个非末块回 `9000` |
| 响应 chaining | 数据块 + `61XX`，随后 `00 C0 00 00 <Le>`（`GET RESPONSE`） | 短 APDU 响应超过 256 字节时使用（`XX=0` 表示剩余 >255）；本实现同时接受 `80 C0 ...`（规范示例中的写法） |
| 扩展长度 | 命令 `80 10 P1 00 00 <Lc hi lo> <payload> 00 00`；响应整包 + `9000` | 扩展请求必须用扩展响应；authenticator 必须同时支持短/扩展解析 |

常量与编解码在 `crates/librekey-nfc/src/apdu.rs`，状态字：`9000` 成功、`9100` 状态更新、`61XX` 还有数据、`6700` 长度错、`6985` 条件不满足（未选择/无待取响应等）、`6A82` Applet 不存在、`6A86` P1/P2 错、`6D00` INS 不支持、`6E00` CLA 不支持。

## 2. `librekey-nfc` 结构

`no_std`、无 alloc、零第三方依赖（与 `librekey-ble` 定位一致）：

* `apdu`：`parse_command`（短/扩展 APDU 全 case）、`encode_select(_aid)`、`encode_deselect`、`encode_msg_short/extended`、`encode_chain_chunk`、`encode_get_response`、`encode_nfc_getresponse`、`encode_response`、`sw_more_data`。
* `server::NfcServer`（设备侧状态机，`MAX_MSG = 1024`）：
  * `handle_apdu(apdu, now_ms, out) -> Result<ApduAction, NfcError>`：处理 SELECT / DESELECT / chaining / GET RESPONSE / GETRESPONSE / 超时；协议错误直接写入带 SW 的 APDU 响应；完整 CTAP 消息返回 `ApduAction::ProcessCtap`，通过 `request()` 取出（`CTAP 命令字节 || CBOR`）。
  * 同步应答：`respond(ctap_response, now_ms, out)`（短请求自动按 256 字节 + `61XX` 分块；扩展请求整包返回）。
  * 异步应答：`respond_status(status, now_ms, out)` 发 `9100`，完成后 `finish(ctap_response, now_ms)`，下一次 `NFCCTAP_GETRESPONSE` 取回结果；客户端未在 P1 置 `0x80` 时 `respond_status` 返回 `GetResponseUnsupported`。
  * 超时：chaining 停顿 `CHAIN_TIMEOUT_MS = 1000 ms`、待处理/未取完响应 `PENDING_TIMEOUT_MS = 30 s`（`tick(now_ms)` 或下次 `handle_apdu` 隐式清理）；RF 场丢失调用 `reset()`。
  * 状态数据（`9100` 的 data）对本层是不透明字节（最多 4 字节），提供约定常量 `STATUS_PROCESSING` / `STATUS_UP_NEEDED`。
* `client::NfcClient`（宿主侧状态机，用于测试与后续 HIL/工具）：
  * `select(now, out)`、`begin_message(payload, extended, getresponse, now, out)`、`feed(resp_apdu, now, out) -> Result<ClientStep, NfcError>`；自动完成 `0x90` 命令 chaining、`9100` 轮询（`NFCCTAP_GETRESPONSE`）与 `61XX` 响应 chaining（`GET RESPONSE`）。
  * 默认整次交换超时 `RESPONSE_TIMEOUT_MS = 30 s`（含等待用户确认）；`response()` 返回 `CTAP status || data`，`ctap_status()` 为首字节，`last_status()` 为最近一次 `9100` 数据。
* 状态字与 APDU 解析错误映射为统一的 `NfcError`（`Status(u16)`、`Timeout`、`InvalidState`、`GetResponseUnsupported` 等）。
* `service::NfcService`（设备侧桥接，泛型 `CtapBackend`）：
  * 首次 SELECT 成功自动调用 `backend.nfc_tap(now)`（贴场即作为 user presence，窗口 120 s）；`on_activated` 也可直接 tap。
  * `handle_apdu` 返回 `NfcStep::Respond(len)`：同步 CTAP 响应直接 `respond`；异步（等待用户确认）且客户端 P1 置位 `0x80` 时回 `9100` + `STATUS_UP_NEEDED`，`tick` 轮询 `backend.poll_response` 后用 `finish` 完成；客户端不支持 `9100` 时 `cancel` + `reset` 并回 ISO `6985`。
  * `on_released` 取消 pending 并 `reset`；`status_hint` 提供 UI 提示。`CtapBackend::{dispatch, poll_response, nfc_tap, nfc_cancel}` 由固件/测试适配到 `Router`。

设备侧内存开销：`NfcServer` 约为 `2 × 1024 B` 收发缓冲 + 少量状态字段；只有真正接线 NFC 的固件才需要实例化。

## 3. 测试（34 项）

`cargo test -p librekey-nfc --offline`：

* `apdu`（7 项）：短/扩展 case 解析、畸形长度拒绝、SELECT/DESELECT/MSG/chaining/GET RESPONSE 字节格式、响应编码与 `61XX` 边界、缓冲区上限。
* `server`（13 项）：SELECT 版本串/错误 AID/P1P2、未选择拒绝、短/扩展往返、短响应 `61XX` + `GET RESPONSE`、`0x90` 命令 chaining、链溢出与超时边界、非 MSG 命令中止链、DESELECT 后忽略命令、未知 CLA/INS 与畸形 APDU、同步/异步 `9100` 轮询与 `finish`、异步 + 短/扩展响应、P1 未置位拒绝 `9100`、待处理超时与 `reset()`。
* `client`（9 项）：SELECT 字节与状态映射、参数校验与失败后重试、短/命令 chaining/扩展往返、700 字节短响应重组（256/257 边界）、CTAP 错误字在正常响应内返回、`9100` 轮询全流程、异步 + 响应 chaining、轮询超时、未置位 P1 的 `9100` 拒绝与错误状态字映射。
* `service`（5 项）：SELECT tap + 同步往返（后续 APDU 不重复 tap）、异步 `9100` → `tick` finish、无 getresp 支持回 `6985`、release 取消并 reset、`on_activated` 直接 tap。
* `librekey-host/tests/nfc.rs`（4 项集成）：`getInfo` 含 `"nfc"` 且 SELECT tap 满足 makeCredential 的 presence；延迟 tap + `9100` 轮询完成；release 取消 pending 且 USB 继续工作；NFC tap 不会确认 USB-origin pending、`poll_nfc_response` 不偷 USB 响应。

## 4. `librekey-core` Router 集成（已完成）

* `TransportId::Nfc` + `TRANSPORT_NFC = 0x04`；`getInfo` 的 `transports` 数组按 mask 输出 `"nfc"`（与 `"usb"`/`"ble"` 并列）；`ui::transport_tag` / `KeypadOledPlatform` 显示 `[NFC]`。
* `Router::on_nfc_ctap(payload, now)`：直接把 `CTAP 命令字节 || CBOR` 送入 `Authenticator`（transport = `Nfc`、cid = 0），再执行 NFC presence 检查并排空 outbox；`note_nfc_tap(now)` 记录贴场时间；`poll_nfc_response(out)` 取走 NFC 的 CBOR 响应（非 CBOR 仍走 USB/BLE 链路）；`cancel_nfc()` 取消该 origin 的 pending。
* 自动 UP：`NFC_PRESENCE_WINDOW_MS = 120_000`；`try_nfc_confirm` 仅在 pending origin 为 `Nfc` 且状态非 `Pending::Uv` 时消费 tap（消费后清零）；NFC origin 不排 CTAPHID `KEEPALIVE`。
* 固件侧 `NfcService` + `CtapBackend` 把 `Router` 暴露给 APDU 层（见上节）；host 集成测试 `crates/librekey-host/tests/nfc.rs` 用 `Bridge` 适配真实 `Router<MemoryStorage, HostPlatform>` 验证。

## 5. 硬件接入（CH32V307 + PN532，已完成驱动与板级接入）

选用 **CH32V307 DevKit + PN532 HSU/UART** 原型路线：

* **接线**：CH32 PB10 (`USART3_TX`) → PN532 `RXD`，PB11 (`USART3_RX`) ← PN532 `TXD`，115200 8N1；PN532 DIP `I0=0 / I1=0` 选择 HSU 模式；IRQ 不接，主循环 5 ms 轮询；PN532 3.3 V 峰值约 100 mA，就近 10 µF + 100 nF 去耦。
* **驱动 `crates/librekey-pn532`**（`no_std`、零依赖）：PN532 帧编解码与 ACK 状态机（`frame.rs`）、命令编码/解析（`commands.rs`：`GetFirmwareVersion 0x02`、`SAMConfiguration 0x14`、`SetParameters 0x12`、`TgInitAsTarget 0x8C`、`TgGetData 0x86`、`TgSetData 0x8E`）、target-mode 状态机（`target.rs`：ISO14443-4 PICC，ATQA `04 00`、SAK `0x20`、`PARAM_ISO14443_4_PICC = 0x30`，支持 258 字节扩展帧、超时退避重试、释放/重启握手）。
* **板级配置/固件**：`boards/ch32v307-pn532.kdl` 增加 `nfc { controller "pn532"; bus "uart"; tx "PB10"; rx "PB11"; baud 115200 }`；`librekey-board-config` 解析/校验（仅 ch32v307 + pn532 + uart、引脚冲突检查）并生成 `BOARD_HAS_NFC` / `BOARD_NFC_CONTROLLER` / `BOARD_NFC_BAUD` / `board_nfc_tx_pin!` / `board_nfc_rx_pin!`，`BoardInfo.transports.nfc`；新板 crate `boards/ch32v307-pn532`（`Pn532Uart` 直接读写 USART3 寄存器实现 `ByteIo`）；`firmware/ch32v307` 新增 `pn532` feature，`run_pn532` 在 CTAPHID 循环 `after_event` 中依次 `NfcService::tick` 与 `Pn532Target::poll`。
* **原理图**：`docs/schematics/ch32v307-pn532-schematic.kdl` 及渲染的 `.svg`/`.png`；构建/烧录 recipe：`just build-ch32v307-pn532` / `check-size-ch32v307-pn532` / `flash-ch32v307-pn532`（产物独立放 `target/ch32v307-pn532/`）。

未完成：真机 WebAuthn 联调（Android Chrome / iOS Safari）、天线/PCB 射频与认证（产品化阶段）、`docs/roadmap.md` 的 NFC 状态同步。
