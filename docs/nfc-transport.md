# NFC（ISO 7816-4 / CTAP2 over NFC）传输设计

更新日期：2026-12-17
当前状态：**纯逻辑层已完成**（`crates/librekey-nfc`，29 项 host 测试）；**尚未接入任何 NFC 硬件，也未接入 `librekey-core` 的 `Router`**。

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

设备侧内存开销：`NfcServer` 约为 `2 × 1024 B` 收发缓冲 + 少量状态字段；只有真正接线 NFC 的固件才需要实例化。

## 3. 测试（29 项）

`cargo test -p librekey-nfc --offline`：

* `apdu`（7 项）：短/扩展 case 解析、畸形长度拒绝、SELECT/DESELECT/MSG/chaining/GET RESPONSE 字节格式、响应编码与 `61XX` 边界、缓冲区上限。
* `server`（13 项）：SELECT 版本串/错误 AID/P1P2、未选择拒绝、短/扩展往返、短响应 `61XX` + `GET RESPONSE`、`0x90` 命令 chaining、链溢出与超时边界、非 MSG 命令中止链、DESELECT 后忽略命令、未知 CLA/INS 与畸形 APDU、同步/异步 `9100` 轮询与 `finish`、异步 + 短/扩展响应、P1 未置位拒绝 `9100`、待处理超时与 `reset()`。
* `client`（9 项）：SELECT 字节与状态映射、参数校验与失败后重试、短/命令 chaining/扩展往返、700 字节短响应重组（256/257 边界）、CTAP 错误字在正常响应内返回、`9100` 轮询全流程、异步 + 响应 chaining、轮询超时、未置位 P1 的 `9100` 拒绝与错误状态字映射。

## 4. 与 `librekey-core` Router 的集成（下一步，未做）

当前 `Router` 只消费 CTAPHID 帧（`Inbound { cid, cmd, len }` + `TransportId::{Usb, Ble, Other}`）；NFC 没有 CTAPHID 通道/INIT/PING，需要一条直接承载 CTAP2 的链路，而不是复用 `CtapHidLink`：

1. Router 增加 NFC 入口（例如 `Router::on_nfc_ctap(transport, payload)` 或独立的 `NfcLink`），把 `NfcServer::request()` 得到的 `CTAP 命令字节 || CBOR` 直接交给 `Authenticator` 的消息处理路径（相当于 CTAPHID `CBOR` 消息的负载，但无通道号）。
2. 响应从 `outbox` 取回后交给 `NfcServer::respond` / `respond_status` + `finish`；需要把"等待用户确认"映射为 `9100 STATUS_UP_NEEDED` 轮询（规范建议 800 ms 内回复每个 APDU，因此不能用阻塞式等待）。
3. NFC 的 UP 语义：CTAP 2.2 将“贴场”本身视为 user presence（`NFC userPresent flag`，上电后两分钟内有效），与板载按键/内置 PIN 的 UI 提示路径需要对齐，并补充 `TransportId`（当前可用 `Other(u8)`，或新增 `Nfc` 并同步 UI 标签/测试）。
4. 并发：NFC 与 USB/BLE 共用同一 `Authenticator` 与存储；pending 期间后到请求按现有 busy 规则处理。

## 5. 硬件接入（待定）

尚未决定采用外置 NFC 前端（如 ST25R/I2C-SPI NFC 控制器 + 外置天线）还是带 NFC 的 MCU（如 ST25DV/NFC 系列或 CH/NXP 带 NFC 目标）；确定后只需实现一层"收 APDU 字节 → `NfcServer::handle_apdu` → 发响应字节"的薄驱动，并处理：

* ISO 14443-A 被动/主动模拟与场丢失检测（调用 `reset()`）；
* 800 ms APDU 应答预算（主循环不能长阻塞；OLED 刷新等需拆分）；
* 天线/PCB 布局与射频认证（产品化阶段）。

未完成清单：Router/固件接线、硬件驱动、真机 WebAuthn 联调（Android Chrome / iOS Safari）、`docs/roadmap.md` 的 NFC 状态更新。