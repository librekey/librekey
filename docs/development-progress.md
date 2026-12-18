# 开发进度

更新日期：2026-12-18（UTC+8）
设计依据：[`design-input-pin-ble.md`](design-input-pin-ble.md)
2026-12-18 质量评审后的改进工作第一轮已验收：任务清单、验收标准与验收记录见 [`improvement-plan.md`](improvement-plan.md)，未决事项（D1–D13）也记在该文件。

## 总览

| 阶段 | 状态 | 提交 | 说明 |
| --- | --- | --- | --- |
| 基础（core + CH32V203 固件） | ✅ 已完成 | `ff82af1` | host 35 项测试通过；固件 `cargo build --release` 通过（未上真实硬件） |
| P1：UI 接口重构 | ✅ 已完成（host + 固件单按键） | `ce782c2` | `Platform::set_prompt/poll_user`、`Prompt`/`UserEvent`、`UiModel`、`Pending` 带 origin(transport+cid) |
| P2：内置 PIN（LKS2） | ✅ 已完成（核心 + 板级 UI） | `ce782c2` / `089a1fa` | SetFirst / Verify / Change 流程、重试与阻塞、`getInfo` 选项矩阵、clientPIN 拒绝；10 项新测试；板级键盘/OLED 驱动见下 |
| P3：传输拆分与 Router | ✅ 已完成 | `96cb74c` | `CtapHidLink` 独立 + `Authenticator` 引擎 outbox + `Router`（USB + BLE 链路）；4 项新测试 |
| P4a：BLE 公共层 | ✅ 已完成 | `91e3597` | `librekey-ble`：`BleBackend`、GATT 分片/重组、`BleSecurityPolicy`、伴生帧协议 + `AckTracker`；11 项新测试 |
| P4a：伴生 MCU 固件 + CH32V203 UART 接入 | ⏳ 未开始 | — | 需要 CH582/CH592 目标板与 SDK，见下文「下一步」 |
| P4b：BLE 内置后端（ESP32-C3 先行） | ✅ 已完成（编译链接通过，未上真实硬件） | `9bed8f7` | `chips/esp32c3` + `firmware/esp32c3`：esp-radio BLE + trouble-host GATT（0xFFFD）/SMP 配对、`NativeBle: BleBackend`、`CtapBleBridge` 复用 Router；ESP32-C 家族共用代码；详见 [`esp32.md`](esp32.md) |
| 板级 UI：3×4 键盘 + SSD1306 OLED + 设置菜单 | ✅ 已完成（未上真实硬件） | `089a1fa` | `librekey-ui` 纯逻辑（17 项测试）+ 固件 `board.rs`；改 PIN 可用，解绑 BLE 为占位提示 |
| P5：高级 UI（WYSIWYS、解绑 BLE 实操、更多设置项） | 🟡 部分完成 | `089a1fa` | 设置菜单骨架/改 PIN 已落地；WYSIWYS 展示与解绑 BLE 动作待 BLE 后端 |
| 板抽象重构：`librekey-board` + `boards/*` | ✅ 已完成（编译链接通过，未上真实硬件） | `87d8523` | 芯片/存储/外设（输入、LCD/OLED、LED、指纹、控制台）分层；`ButtonPlatform`/`KeypadOledPlatform` 泛型化；CH32V203 与 ESP32-C3 固件 `board.rs` 移除，逻辑迁入板级 crate；host 新增 19 项测试 |
| 开发工具：`justfile` + 打包脚本 | ✅ 已完成（打包已验证，烧录仅验证缺工具提示） | `148223f` | `just doctor/test/build/size/package/flash-ch32/flash-ch32-wlink/flash-esp32/monitor-esp32/clean`；`scripts/package.sh` 生成 `dist/librekey-<version>-<rev>.tar.gz`（CH32 ELF/BIN/HEX、ESP32 ELF 及有 espflash 时的 merged bin、BUILD-INFO、SHA256SUMS） |
| 安全缺陷分析与加固（第一至第三批） | ✅ 已完成（测试 + 四目标 `cargo check` 通过） | `a45873b` | CTAP 错误语义、PIN token/配置授权、BLE 安全策略、密钥清零与 DRBG ratchet、internal-PIN 能力声明、非驻留无状态凭据 ID 封装（LKS4）、文档与回归测试；剩余硬件/架构项见 [`security-limitations.md`](security-limitations.md) |
| 原理图/架构图：KDL 文本定义 + SVG/PNG 渲染 | ✅ 已完成（三张图已渲染检查，未做物理 PCB 校验） | `fe92385` | 新 host crate `librekey-schematic`（官方 `kdl` 6.7.1）；`docs/schematics/*.kdl` 定义 CH32V203 参考板、ESP32-C3 devkit、架构总览，`just schematics` 输出 SVG + PNG（本机 headless Chrome 栅格化） |
| 原理图视觉样式：4 套主题 + 专业版式 | ✅ 已完成（三张图与 4 样式对照均已渲染检查） | `54226ed` | `theme.rs`：`paper`/`blueprint`/`dark`/`mono`（含别名）；`style="…"`、`--style`/`--themes all`/`styles`；网格、图框四角、页眉强调条、面板投影/色条、焊盘端点；`just schematics-styles` 输出 `docs/schematics/styles/` |
| Pinout 海报风样式（参考 Longan Nano pinout） | ✅ 已完成（架构图与 CH32 pinout 预览已渲染检查） | `6be6500` | 新主题 `pinout`（别名 `poster/colorful/tag/sipeed`）：橙色标题横幅 + 描边 badge、淡蓝引脚名 chip、按 `note-color` 的粉彩功能标签、红/黑实心电源/GND 胶囊；`just schematics-styles` 额外输出 `styles/ch32v203-ref-schematic-pinout.{svg,png}` |
| 手绘风格（sketch） | ✅ 已完成（架构图与 CH32 sketch 预览已渲染检查） | `fd8dd76` | 新主题 `sketch`（别名 `handdraw/handdrawn/hand/doodle/notebook`）：暖色纸张 + 点阵网格、手写字体栈、图形层 `feTurbulence`+`feDisplacementMap` 抖动滤镜、文字独立 labels 层不畸变；`just schematics-styles` 额外输出 `styles/ch32v203-ref-schematic-sketch.{svg,png}` |
| 8-bit 像素风格（pixel） | ✅ 已完成（架构图与 CH32 pixel 预览已渲染检查） | `0a0adfc` | 新主题 `pixel`（别名 `8bit/8-bit/pixelart/pixel-art/nes/retro/arcade`）：NES 风深色调色板、像素棋盘格背景、阶梯缺角矩形、纯黑硬投影、方块端点/箭头、像素字体栈、粗描边街机边框；`just schematics-styles` 额外输出 `styles/ch32v203-ref-schematic-pixel.{svg,png}` |
| 文档主图切换 8-bit 像素风 | ✅ 已完成（三张文档主图已按 pixel 重渲染检查） | `2a69a21` | 三份 `docs/schematics/*.kdl` 根节点写入 `style="pixel"`；`just schematics` 产出 pixel 版 `ch32v203-ref-schematic` / `esp32c3-devkit-schematic` / `architecture-overview` 主图；渲染器未写 style 时默认主题仍为 `paper`，其余样式对照仍在 `docs/schematics/styles/` |
| CTAP 2.1 协议能力补全：权限令牌、扩展、largeBlobs、config、attestation | ✅ 已完成（host 测试全过；两固件编译链接通过） | `925a5de` | `PinUvAuthToken` 权限模型（0x09 权限位/绑定/30 s 超时/UP 后降为 lbw）；hmac-secret / credBlob / largeBlobKey / minPinLength 扩展；`authenticatorLargeBlobs`（0x0C）；`authenticatorConfig`（0x0D：toggleAlwaysUv、setMinPINLength）；packed 自证明；常驻凭据全局签名计数；状态快照 LKS3；存储缩到 8 KiB、凭据槽 8 个、代码区 120 KiB 以容纳功能；新增 4 项 flows 集成测试 |
| 架构优化：冷热存储分离、损坏锁定与接口收敛 | ✅ 已完成（160 项 host 测试通过；四芯片固件 release 构建通过） | `66e3696` | LKS5（epoch）+ 12 KiB 默认存储（两 4 KiB bank + 4 KiB 热区日志；CH32V203 紧凑 7.5 KiB 布局）；`MAX_STATE_LEN = 3314`；损坏快照显式锁定（仅 getInfo/reset）；`Origin` 枚举、`Rng`/`UiPlatform` 拆分、Router 未知传输丢弃；事务式提交、CI、随机化往返测试与文档同步 |
| 安全与传输架构收敛（评审整改） | ✅ 已完成（188 项 host 测试通过；12 个固件目标 release 构建通过） | `30bcf9a` | 密钥 Drop 清零；`getNextAssertion`/largeBlobs 分片绑定 Origin + 30 s 超时；PIN 重试持久化失败 fail-closed；outbox 公平排空（跳过忙链路）/keepalive 槽回收；Router 按 `transport_mask` 只建所需链路；状态快照 `LKS` v6（兼容读取旧 `LKS5` 并在下次提交重写）；PIN/列表上限常量单源；板级 build.rs 共享 driver；抽出 `chips/rp-common`；getInfo 静态 CBOR 预编码与 `Router::tick` 非内联回收 CH32 体积；文档同步 |
| ESP32 非阻塞 Passkey 输入与文档收敛 | ✅ 已完成（190 项 host 测试通过；ESP32 七款 release 构建通过） | `3adc5b9` | ESP32 配对码输入改为 `PasskeyEntry` 状态机 + 每 10 ms 非阻塞轮询，不再卡住 BLE/CTAPHID 主循环最长 30 s；policy 为 `Reject` 时不再误弹输入；抽离纯逻辑并补 2 项 host 单测；同步 STM32 128 KiB 代码区/阻塞擦除说明与 porting/安全文档 |
| USB 传输循环单源化 | ✅ 已完成（190 项 host 测试通过；12 个固件目标 release 构建通过） | `904049b` | `librekey-usb` 两个 embassy-usb 版本共用 `ctaphid_loop!` 宏（reader/device 循环、5 ms tick、响应排空），仅保留各自的描述符构建胶水；CH32V203 体积保持 123114 / 123392 B 不变 |
| USB 胶水统一 / UI 职责拆分 / largeBlobs 独立存储 | ✅ 已完成（192 项 host 测试通过；13 个 board profile 检查、12 个固件目标 release 构建通过） | `16b07e6` | `librekey-usb` 抽出 `usb_config!`、`declare_transport_buffers!`、`ctaphid_hid_config!`、`ctaphid_run!`，0.6/0.7 仅差 0.7 的 `interface_name`；`UiPlatform` 拆为 `PromptSink + UserInput`，`KeypadOledPlatform` 把显示/LED 输出移到 `UiRenderer`；`State` 拆出 `LargeBlob`，状态快照升为 v7（`MAX_STATE_SNAPSHOT_LEN=2288`，不含 blob），`Storage` 增加 `supports_large_blobs/commit_large_blob/read_large_blob`，`FlashStore` 增加两 bank blob 区（默认 20 KiB，RP/ESP32 启用；CH32 7.5 KiB 与 STM32 12 KiB 因代码区/扇区限制保留 v6 嵌入），旧 v6/v5 自动迁移；CH32 代码区 122 820 / 123 392 B（余 572 B）；文档同步 |
| 时间换算去 64 位除法与 CH32 体积回收 | ✅ 已完成（191 项 host 测试通过；12 个固件目标 release 构建通过） | `91084b6` | 新增 `librekey-core::time`（32 位分块 div/mod、`ticks_to_ms`、`blink_even`），替换 CH32/USB/RP/STM32/ESP32 的 `Instant::as_millis()` 与 LED 闪烁周期中的 u64 除法，移除 `__udivdi3`/`__umoddi3`/`u64_div_rem`；CH32V203 代码区 122 164 / 123 392 B（余 1 228 B，净省 950 B）；`PinEntry::wipe` 长度写入改为 volatile；同步 CH32/roadmap 文档 |
| 代码清理 / 封装收敛 / 缺陷排查 | ✅ 已完成（197 项 host 测试通过；16 个 board profile 检查通过；CH32V203/208/307、STM32F411、RP2040/2350、nRF52840、ESP32-P4/C3/C2 release 构建通过；CH32V203 122 820 / 123 392 B） | `bb17a4f` | 修复 nRF 提交把 `now_ms` 改回 u64 除法导致 CH32V203 链接溢出（新增 `time::ticks_to_ms_hz` 常量折叠快路径，统一 USB 与 6 个板级 `now_ms`）；`UsbIdentity::from_parts` + core `MANUFACTURER` 收敛 8 个固件的 USB 身份构造与各芯片重复常量，删除未用 `HID_REPORT_DESCRIPTOR`；板级启动抖动采集收敛为 `librekey_board::gather_timing_jitter`；ESP32 控制台读错误/EOF 不再误判为 Closed 而取消 Passkey Entry 输入；修正 RP/ESP32 存储容量与 STM32 扇区等过时注释/README（RP 20 KiB 五扇区、ESP32-P4 24 KiB 分区） |
| 热路径性能与内存整理 | ✅ 已完成（197 项 host 测试通过；16 个 board profile 检查通过；9 个固件目标 release 构建通过；CH32V203 123 276 / 123 392 B，余 116 B） | `1df83b1` | `Authenticator` outbox 改为预分配槽位 + 索引 FIFO：`queue_tx` 只拷贝实际 payload（不再在栈上清零/拷贝 1 KiB 临时缓冲），`flush_outbox` 排空只移动 3 字节索引、不再搬移 1 KiB 消息体；CTAPHID PING 重组回显直接从 `rx_buf` 拷贝到 `tx_buf`（去掉 1 KiB 栈临时）；USB HID reader 队列由 `try_send`（满时静默丢包）改为 `send().await` 背压；USB 主循环改为先排空响应包再调用 `after_event`，避免阻塞式 OLED 刷新拖慢主机应答；修正 `crypto.rs` 错位文档注释；`librekey-core` 独立 `cargo test` 补 `cfg(test)` 的 `extern crate alloc`。已评估并放弃：`p256`/`sha2` 提到 `opt-level = 3` 会让 CH32V203 溢出约 20 KiB；OLED 单次刷新限 2 页（分步刷新）会增加约 276 B 代码、仅余 16 B，均不采用 |
| NFC 传输纯逻辑层（`librekey-nfc`） | ✅ 已完成（29 项 host 单测；后由下一行接入 Router/硬件） | `5836e1e` | 新 `no_std` 零依赖 crate `crates/librekey-nfc`：CTAP2 over NFC ISO 7816-4 APDU 解析/编码（短/扩展长度、SELECT/DESELECT、`NFCCTAP_MSG` `0x10`、`NFCCTAP_GETRESPONSE` `0x11`、`NFCCTAP_CONTROL` `0x12`、`GET RESPONSE` `0xC0`）、`90 10 ...` 命令 chaining、`61XX` 响应 chaining、`9000/9100/61XX/67xx/69xx/6Axx/6D00/6E00` 状态字、`NfcServer`（同步 `respond` / 异步 `respond_status`+`finish`、chaining 与待处理超时、P1 bit7 门控、`reset()`）与 `NfcClient`（AID 选择、短/扩展/链式发送、`9100` 轮询、响应重组、30 s 超时）；新增 `docs/nfc-transport.md` 与 README/CI 登记 |
| CH32V307 + PN532 NFC 板与驱动 | ✅ 已完成（host 252 项测试通过；devkit/NFC 两版固件 release 构建通过，NFC 版 122 990 / 241 664 B；未上真机） | `d926aea` | `crates/librekey-pn532` 帧/命令/target 驱动、`librekey-nfc::NfcService`、`librekey-core` NFC 直接传输（`TransportId::Nfc`、`on_nfc_ctap`、贴场自动 UP）、board-config `nfc` 块、`boards/ch32v307-pn532`、`firmware/ch32v307` `pn532` feature、原理图与 just recipes；详见下节 |
| 质量评审后的改进（第一轮，A 路 + B 路） | ✅ 已验收（干净副本、全新 target 目录；269 项 host 测试通过；15 个固件全部链接，CH32V203 123 312 / 123 392 B，余 80 B；未上真机） | `824a2ef`（A 路）、紧随其后的提交（B 路） | A 路（协议核心）：0x05/0x09 的 `pinUvAuthParam` 改为可选、`getInfo` 声明 `pinUvAuthToken`、无屏设备 reset 上电 10 s 窗口、连续 3 次 PIN 错误返回 `PIN_AUTH_BLOCKED`、广播 CID 上的 `CANCEL`、INIT 能力字节 0x0D、未定义权限位忽略、扩展值类型处理；新增 32 个外部密码学向量、真实闪存存储上的集成测试、双 bank 损坏时锁定；CH32V203 回到预算内。B 路（文档、工具链、移植）：许可文本；CI 加 `permissions`、固定工具链 `1.100.1`、固件 clippy；STM32F411 USB PID 改为 `0x0009`；CH32V307 移除熵源软件回退；`scripts/package.sh` 兼容 bash 3.2；注释与文档同步。验收记录见 [`improvement-plan.md`](improvement-plan.md) |

最新测试计数（2026-12-18 验收，干净副本）：core 27、host 66（flows 26 + flash_store_flows 3 + ui_pin 13 + router 9 + ble_frames 6 + nfc 4 + storage_resilience 5）、librekey-store 19、librekey-ble 30、librekey-nfc 34、librekey-pn532 14、librekey-ui 21、librekey-board 19、librekey-board-config 11、板级 crate 共 12（CH32V203/CH32V208/CH32V307/CH32V307-PN532/STM32F411/RP2040/RP2350/nRF52840 各 1，ESP32 devkit 4，ESP32-P4 0）、librekey-schematic 16，共 **269** 项，全部通过（`cargo test --workspace --exclude librekey-fw-esp32`；ESP32 固件为 RISC-V `no_main` 且 `esp-hal` 与 `ch32-hal` 的 `critical-section` restore-state feature 冲突，host 测试需排除）。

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

### 板级 UI：键盘 + OLED + 设置菜单（`089a1fa`）
* 新 crate `crates/librekey-ui`（`no_std`、无依赖、无 alloc，host 单测 17 项）：
  * `keypad.rs`：`Key`（`1..9 * 0 #`，row-major `bit = row*3+col`）、`KeypadScanner` —— 15 ms 去抖（只接受稳定单键）、`Pressed` / 长按 700 ms `LongPressed`（只触发一次）。
  * `pin_entry.rs`：`PinEntry`（63 字节，`reset`/`Drop` 用 `write_volatile` 清零）与 `PinAction`：数字按 prompt `max_len` 追加、`*` 退格、`#` 提交（不足 4 位返回 `Incomplete`）、长 `*` 清空、长 `#` 取消。
  * `menu.rs`：`Menu`（`Change PIN` / `Unpair BLE` / `Back`；`2`/`8` 上下、`#` 选择、`*` 或任意长按返回）。
  * `display.rs`：`DisplayBuffer` 128×64（8 pages × 128 B，bit0=页顶行）、5×7 ASCII 字体（小写折叠为大写）、`draw_char/draw_str(_centered)`、SSD1306 初始化序列/页头命令/地址 `0x3C`、渲染器 `render_idle/touch/pin/menu/message` 与 `copy_page_from`。
* 固件 `firmware/ch32v203/src/board.rs`：
  * `KeypadHw`：行 PC0..PC3 推挽输出（空闲高、逐行拉低）、列 PC4..PC6 上拉输入；`scan()` 返回 12 位 active mask。
  * `Ssd1306`：`I2c::new_blocking::<1>(I2C1, PB8, PB9, 400 kHz)`，I2C 超时 20 ms；`flush()` 只发送与影子帧缓冲不同的页（`[0x00, 0xB0|page, 0x00, 0x10]` + `[0x40, 128 B]`），失败保留影子以便下次重传。
  * `BoardPlatform`：PA0 确认键 / PA2 取消键（高有效下拉），`Prompt` 复制为 owned（RP ≤32 B、用户名 ≤16 B），`UiModel::render` 提供标题/重试行与 LED 模式；PIN 提示下数字进 `PinEntry`，`#`/PA0 提交生成 `PinBuffer` → `UserEvent::Pin(Entered)`，长 `#`/PA2/PA0 长按 → `Pin(Cancel)`；触摸提示下 `#`/PA0 短按 → `Confirm`，`*`/PA2/PA0 长按 → `Deny`；`ui_generation()` 仅在状态变化时递增；2 s 临时提示（`PIN UPDATED` / `NO PIN SET` / `NO BLE` 等）可被任意键清除。
  * 空闲态：长按 `#` 打开菜单；`ChangePin` 由主任务调 `start_change_pin(now)`，`take_change_pin_result()` 结果转 toast；`UnpairBle` 目前显示 `NO BLE` 占位。
* 固件 `main.rs`：启动即 `set_uv_mode(true)`（内置 PIN 成为默认 UV，持久化到 LKS2）；LED 按 `UiView.led` 驱动（触摸慢闪 400 ms、BLE 快闪 120 ms、PIN 常亮，WINK 80 ms 覆盖）；OLED 仅在 `ui_generation()` 变化或失败重传（1 s）时重绘；把 `BoardPlatform`/`Router`/`Ssd1306`/`DisplayBuffer` 的构造放进设备 future 内部，避免 router 在 embassy 任务池里重复一份（任务池 28.5 KiB → 16.0 KiB）。
* 核心 `Router::tick`：无 pending 时也轮询 `Platform::poll_user`（空闲轮询），让板级菜单/键盘/toast 生效；空闲期返回的事件被核心忽略；`HostPlatform::poll_user` 在无 prompt 时不消费脚本事件（新增 1 项 router 测试）。
* 文档：`docs/ch32v203.md` 新增「Board UI: keypad + SSD1306 OLED」接线、按键表、界面、菜单动作与上板核对项。

### P4b — ESP32-C3 原生 BLE 后端（2026-12-17，未上真实硬件）
* **共享存储 crate**：把 CH32V203 的双 bank 快照存储抽为 `crates/librekey-store`（`no_std`、10 项 host 测试，含 NOR 语义假 flash）；`chips/ch32v203/src/store.rs` 变薄 shim（按 feature 给出 `FLASH_BYTES`/`STORE_OFFSET`），CH32V203 固件回归通过。
* **BLE 公共层扩展 `librekey-ble`**：
  * 新模块 `fido`：FIDO over BLE 常量/UUID、`FidoFrameAssembler`（首片 `CMD(bit7=1)|HLEN|LLEN|data`，续片 `SEQ 0..0x7F`；错序/超长报错并复位；允许空帧）、`FidoFrameSplitter`（按 `min(ATT_MTU-3, 512)` 分片）、`CtapBleBridge`（见下）、`HostOutcome`、`build_hid_reports`；9 项新单测（`librekey-ble` 共 20 项）。
  * `CtapBleBridge`：BLE 侧对只认 CTAPHID 的 `Router` 做适配——连接时 `link_up()` 发一次合成 CTAPHID `INIT` 取 CID；主机 `MSG(0x83)` ↔ CTAPHID `CBOR(0x10)`、`CANCEL(0xBE)` ↔ `0x11`、`PING(0x81)` 本地回显、`KEEPALIVE(0x82)` ↔ CTAPHID `0x3B`（1=处理中，2=需要触摸）、`ERROR(0xBF)` ↔ `0x3F`（取消 `0x2D` 映射为载荷 `[0x2D]` 的 MSG 帧）。`librekey-core` 零改动。
  * `BleBackend` 新增默认方法 `pairing_passkey(u32)`（KeyboardOnly/Passkey Entry 本地输入 6 位码），`lib.rs` 重导出 `BleSecurityPolicy`/`PolicyAction` 与 `fido` 类型。
* **host 端到端测试**：`crates/librekey-host/tests/ble_frames.rs` 6 项，经真实 `Router` 验证 PING 本地回显、MSG `getInfo` 往返、大帧/大 PING、未知命令、空 MSG、重连重建合成通道。
* **芯片层 `chips/esp32c3`（`librekey-esp32c3`）**：
  * `store.rs`：re-export `librekey-store`，C3 几何 `SECTOR_SIZE=4096`、`STORE_BYTES=16 KiB`（双 bank 各 8 KiB = 2 个扇区），const assert 对齐。
  * `hw.rs`：`Entropy`（`esp_hal::rng::Rng` 硬件 RNG）、`HwFlash`（`FlashRegion` → `PageFlash`：`read/write` 相对分区偏移，`erase` 擦除 4 KiB 扇区；只擦非活动 bank）。
  * `ble.rs`：`NativeBle: BleBackend`（静态 embassy-sync 通道 `RX_REPORTS`(4)/`TX_REPORTS`(16)/`CONTROLS`(8) + `Signal`：`ADV_CHANGED`/`PAIRING_IO`/`PASSKEY_INPUT`/`UNBIND`）；`FidoService`（`0xFFFD`：control_point 512B write/无响应写 authenticated、status notify authenticated、control_point_length `[0x00,0x02]` 读、revision_bitfield `0x20` 读/写）；`#[gatt_server(attribute_table_size = 32, connections_max = 1)]`；`peripheral_task`（默认不广播，等待发现窗口→可连接广播 `0xFFFD`+`LibreKey-C3`→accept→挂 GATT server→`link_up` 注入合成 INIT→未加密则 `request_security()`→`connected_loop`）；`connected_loop` 处理 GATT 写（先 `accept().send().await`，再校验 `secure_link()` = encrypted && authenticated）、`PassKeyInput`（`PairingPasskeyInput`→`pairing_io`→`pass_key_input(code)`/超时 `pass_key_cancel`）、`PassKeyConfirm/Display`（仅 DisplayYesNo 确认，否则取消）、`Encrypted`/`PairingComplete`/`PairingFailed`/`BondLost` 上报 `CONTROLS`、`UNBIND`→`clear_bonds`（`remove_bond_information` 循环清 RAM 绑定表）；`run(controller, resources, address)` 构建 trouble-host 栈（`IoCapabilities::KeyboardOnly`、静态随机地址）并 join runner 与 `peripheral_task`。
* **固件 `firmware/esp32c3`（bin `librekey-esp32c3`）**：
  * `partitions.csv`（4 MiB）：`nvs`、`phy_init`、`factory` app 2 MiB @0x10000、`storage` custom `0x40/0x00` 16 KiB。
  * `board.rs`：`BoardPlatform`（GPIO9 BOOT 按钮：触摸提示下降沿→`Confirm`；空闲下降沿→`take_discovery_request()` 打开 60 s 发现窗口；无 OLED/键盘/LED，`PromptKind::Pin` 不回答 → 走 clientPIN 模式 `uv_mode=false`）。
  * `main.rs`：`esp_hal::main` + embassy `join`：`ble::run` 与 10 ms `device_loop`；`device_loop` 用 `Router::new(FlashStore, BoardPlatform)` + `NativeBle` + `BleSecurityPolicy::new(KeyboardOnly)`，依次处理控制事件→策略动作（含 `PairingPasskeyInput` 时在 USB Serial/JTAG 控制台提示输入 6 位配对码，30 s 超时）、发现窗口超时、BOOT 请求开窗、BLE 报告进 Router、Router 出站包发 BLE（满时保留 1 个 pending 包回压重试）。
  * 启动：`ClockConfig`（`CpuClock::max` + `BleLpClkConfig::Xtal`）、64 KiB `esp_alloc` 堆、`esp_rtos::start(timg0.timer0)`、`Flash` 放入 `StaticCell` 读取分区表找到 `storage` 分区、`UsbSerialJtag` 异步控制台（GPIO19/18）、`BleConnector::new(peripherals.BT, Config::default().with_modem_sleep(false))` + `ExternalController::<_,1>::new`、硬件 RNG 生成静态随机地址（最高两位置位）。
  * 构建：`firmware/esp32c3/build.rs` 给 bin 加 `-Tlinkall.x`（`esp-bootloader-esp-idf` 负责渲染 memory.x/链接脚本到 OUT_DIR）。依赖要点：`esp-backtrace` 需 `println`+`panic-handler`，`esp-println` 需 `jtag-serial`，`esp-bootloader-esp-idf` 需 `unstable-hal`。
* **文档**：新增 [`esp32c3.md`](esp32.md)（后改名并重写为 [`esp32.md`](esp32.md)）；更新 [`design-input-pin-ble.md`](design-input-pin-ble.md) §5.1/§5.3/§5.4/§8/§9；`architecture.md`、`roadmap.md`、`README.md`、`ch32v203.md` 同步。
* **已知限制**：绑定只存 trouble-host 内存表（重启需重配对；`unbind_all` 清 RAM 表）；BLE 地址是每启动一次的静态随机地址而非 RPA；无屏/无键盘/无 LED（配对码走串口控制台，UV 走 clientPIN）；CTAPHID 位约定已按规范修正；尚未在真实 ESP32-C3 开发板上验证。

### 板抽象重构：chip / storage / peripherals（2026-12-17，未上真实硬件）
* 新 crate `crates/librekey-board`（`no_std`、无 alloc、host 可测）：
  * `info.rs`：`BoardInfo` / `ChipInfo{name, hardware_rng, flash_bytes}` / `Transports{usb_hid, ble}` / `PeripheralsInfo{display, keypad, buttons, led, fingerprint, console}` / `StorageInfo{kind, capacity}`，`DisplayKind::{None, Mono128x64}`、`StorageKind::{None, InternalFlash, ExternalFlash}`。
  * `random.rs`：`RandomSource::fill_random(&mut [u8])`。
  * `peripherals/`：`Buttons`、`KeyMatrix`、`Display`（`flush -> Result<(), ()>`，`NullDisplay`，复用 `librekey_ui::DisplayBuffer`）、`Led`（`NoLed`）、`Fingerprint`（`poll -> FingerprintEvent{None,Detected,Confirmed,Rejected}`，`NoFingerprint`）。
  * `platform/button_platform.rs`：`ButtonPlatform<R, B, F = NoFingerprint>`（6 项测试）——触摸提示下确认按钮上升沿或指纹 `Confirmed` → `Confirm`，取消按钮或指纹 `Rejected` → `Deny`；空闲态按键边沿置 `take_discovery_request()`；`Pin` 提示不回应（无键盘板走 clientPIN）。
  * `platform/keypad_oled_platform.rs`：`KeypadOledPlatform<R, B, K, D, L, F = NoFingerprint>`（11 项测试）——原 CH32V203 `board.rs` 状态机整体泛型化：`OwnedPrompt`、`MsgTag` toast（2 s 过期、任意键清除）、PIN 输入提交/取消/TooShort、触摸 `#`/`*`/确认键长按 1.5 s 拒绝、长按 `#` 打开菜单（Change PIN / Unpair BLE / Back，`take_menu_action()`）、指纹确认/拒绝、`ui_view()`/`render()`、`present(now, wink)`（LED 模式 + 仅在 UI generation 变化或 1 s 重试到期时 `display.flush`）。主循环每轮先 `set_time(now)` 再驱动 `Router`。
  * `lib.rs`：`Board` trait（`type Storage`、`type Platform`、`info() -> &'static BoardInfo`、`into_router()`）与统一重导出。
* 新板级 crate `boards/ch32v203-ref`（`librekey-board-ch32v203-ref`）：`Ch32v203RefPins`（FLASH/ADC1/PA1/键盘/按键/I2C1/OLED/LED）→ `Ch32v203RefBoard::new(pins)` 完成 ADC 抖动采样、`FlashStore<HwFlash>`、`KeypadHw`/`ButtonsHw`/`StatusLed`/`Ssd1306` 驱动接线；`BOARD_INFO` 描述 CH32V203（无硬件 RNG、128 KiB flash、USB HID、Mono128x64、16 KiB InternalFlash）；1 项 host 测试。`now_ms()` 由 board crate 提供。
* 新板级 crate `boards/esp32c3-devkit`（`librekey-board-esp32c3-devkit`）：`Esp32c3DevkitBoard::new(flash, USB_DEVICE, GPIO19, GPIO18, GPIO9) -> Result<_, BoardInitError>` 读取分区表并定位 `storage` 分区（校验 ≥16 KiB）、构造 `FlashStore<HwFlash>`、`BootButton`（GPIO9 低有效，映射为 confirm，cancel 恒 false）与 `ButtonPlatform<BoardEntropy, BootButton, NoFingerprint>`；`Console` 封装 USB Serial/JTAG 的日志输出与 6 位 Passkey Entry 输入（30 s 超时）；`into_parts()` 交出 `BoardParts{storage, platform, console}`；`BOARD_INFO` 描述 ESP32-C3（硬件 RNG、BLE、Console、16 KiB InternalFlash）；1 项 host 测试。
* 固件重构：
  * `firmware/ch32v203`：删除 `src/board.rs`，main 只通过 `Ch32v203RefPins` 组装 board、保留 USBD/PA11/PA12 给 USB HID；设备循环每轮 `platform.set_time(now)` → `on_report`/`tick` → 处理 `take_change_pin_result()` / `take_menu_action()` → `platform.present(now, activity == Wink)`；代码区 111776 B（上限 114688），`.bss` 20984 B。
  * `firmware/esp32c3`：删除 `src/board.rs`、分区表/Flash 静态存储/串口提示代码迁入 board crate；`device_loop(BoardParts)` 每轮先 `platform.set_time(now)`；`NativeBle`/`BleSecurityPolicy` 逻辑不变；`esp-bootloader-esp-idf` 仍由固件依赖以使用 `esp_app_desc!`。产物 Total 935059 B（较重构前 -1304 B）。

### 模拟器定位调整
* 桌面模拟器（GUI/CLI、加密 vault、WebAuthn 流程、TCP/虚拟 HID 传输）由兄弟项目 `librepass`（`../librepass`，直接复用 `librekey-core`）承担。
* 本仓库已移除 `librekey-sim` CLI；`librekey-host` 仅保留为测试夹具（`VirtualAuthenticator`、`HostPlatform`、`value` CBOR 树与集成测试），并作为移植参考实现。

## 资源占用（CH32V203RBT6，release）

`cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf --offline` 产物 `librekey-ch32v203`：

| 区段 | 大小 (B) |
| --- | --- |
| `.vector_table` | 1356 |
| `.text` | 118284 |
| `.rodata` | 3148 |
| `.data` | 32 |
| 代码区合计 | **122 820**（上限 123392，余量 572 B） |

> 最新（USB 胶水统一 / UI 职责拆分 / largeBlobs 独立存储）后的代码区合计 122 820 B，余量 572 B；以下为历史基线说明。代码区从 112 KiB 上限改为 120 KiB、固化存储从 16 KiB 缩到 8 KiB（2 bank × 16 页，容量 3840 B ≥ `MAX_STATE_LEN` 3328），常驻凭据表 16 → 8 槽；`sign_der` 改为手写 DER 编码（省掉 `der` 编解码约 4.5 KiB 代码），`.bss` 因凭据表减半反而从 25256 降到 23072。
板抽象重构后代码 +560 B（板级 crate 拆层与泛型平台 bring-up），`.bss` +4976 B（板对象/平台帧缓冲随 `Board` 移入主 future 布局变化）。相比板级 UI 前（98342 B / .bss 13400 B）：代码 +13.4 KiB（键盘/PIN/菜单状态机、字体与渲染器、SSD1306 驱动、I/O 映射），RAM +7.4 KiB。字体/渲染器若需进一步压缩，可把 `glyph` 改为更小的分段查表或去掉部分符号。C8T6（64 KiB flash）仍放不下。

## 资源占用（ESP32-C3，release）

`cargo build -p librekey-fw-esp32c3 --release --target riscv32imc-unknown-none-elf` 产物 `librekey-esp32c3`：

| 区段 | 大小 (B) |
| --- | --- |
| `.text` | 414386 |
| `.rodata` | 58760 |
| `.rwtext` | 5772 |
| `.data` (+`.data.wifi`) | 7784 (+300) |
| `.bss` | 104220 |
| Total（llvm-size -A） | **943237**（factory 分区 2 MiB，含 Wi-Fi/BLE ROM blob；本轮协议补全 +8.2 KiB） |

`.bss` 含 64 KiB `esp_alloc` 堆与 trouble-host `HostResources`；ESP32-C3 有 400 KiB SRAM。

## CTAP 2.1 协议能力补全（本轮）

* **PinUvAuthToken 权限模型**（`authenticator.rs`、`ctap2/client_pin.rs`）：
  * `authenticatorClientPIN` 0x09 `getPinUvAuthTokenUsingPinWithPermissions`：权限位 `mc=0x01/ga=0x02/cm=0x04/be=0x08/lbw=0x10/acfg=0x20`；`permissions==0` → `INVALID_PARAMETER`，`cm/be` → `UNAUTHORIZED_PERMISSION`，`mc/ga` 缺少 `rpId` → `MISSING_PARAMETER`，`forcePINChange` 时返回 `PIN_POLICY_VIOLATION`。
  * 0x05 `getPINToken` 兼容旧行为（等价 MC|GA、不绑定 RP）；0x06/0x07（内置 UV 令牌/重试）返回 `UNSUPPORTED_OPTION`。
  * 令牌绑定 RP ID 哈希（首次 mc/ga 使用时绑定），空闲 30 s 过期 → `PIN_TOKEN_EXPIRED`，权限不足/绑定不符 → `PIN_AUTH_INVALID`；一次用户在场（UP）操作后权限降为仅 `lbw`（0x10）。
  * PIN 长度按 Unicode 码点校验（`min_pin_length`，默认 4）；setPIN/changePIN 记录 `pin_len_codepoints`，changePIN 清除 `force_pin_change`。
* **扩展**（`make_credential.rs`、`get_assertion.rs`、`crypto.rs`）：
  * `hmac-secret`：凭据私钥派生 HMAC 随机量（`"librekey hmac-secret"` / `"... uv"` 标签，无需额外存储）；支持 32/64 字节盐（两个独立 HMAC 拼接），PIN 协议 1/2 的 ECDH（复用 keyAgreement 私钥）+ AES-CBC + `saltAuth` 校验。
  * `credBlob`：≤32 字节随凭据持久化；超长时输出 `false`；`getAssertion` 输出 `credBlob` 或 `false`。
  * `largeBlobKey`：需要 `rk=true`（否则 `INVALID_OPTION`），makeCredential 响应 key 5 与 getAssertion 响应 key 7 输出由凭据私钥派生的 32 字节密钥。
  * `minPinLength`：仅对 `setMinPINLength` 白名单 RP 输出（响应 key 6）。
* **largeBlobs（0x0C）**：状态快照新增 1024 字节序列化数组（初始为 `0x80 || sha256(0x80)[..16]`），分片 get/set，请求需 `lbw` 权限的 `pinUvAuthParam`（消息 `32×0xff || 0x0C 0x00 || offset_le32 || length_le32` / `sha256(set)`）；分片顺序校验（`INVALID_SEQ`）、越界 `LARGE_BLOB_STORAGE_FULL`、最终 16 字节哈希不符 → `INTEGRITY_FAILURE` 且保留旧数组。
* **authenticatorConfig（0x0D）**：签名消息 `32×0xff || 0x0D || subCommand || raw(params)`；`0x01 enableEnterpriseAttestation` → `INVALID_PARAMETER`；`0x02 toggleAlwaysUv`；`0x03 setMinPINLength`（`newMinPINLength`、`minPinLengthRPIDs` ≤2、`forceChangePin`；不可降低 → `PIN_POLICY_VIOLATION`，未设 PIN 时 force → `PIN_NOT_SET`，新最小值大于当前 PIN 码点数时置 `forcePINChange`）。
* **attestation**：makeCredential 返回 `fmt: "packed"` 自证明（`attStmt = {alg: -7, sig}`，凭据私钥对 `authData || clientDataHash` 签名；无 x5c 设备证书）。
* **签名计数**：常驻凭据（rk）使用并递增全局 `global_sign_count`，非驻留凭据用各自的 `sign_count`。
* **getInfo**：版本 `[FIDO_2_1, FIDO_2_0]`，扩展 `[credProtect, hmac-secret, credBlob, largeBlobKey, minPinLength]`，选项新增 `alwaysUv/authnrCfg/largeBlobs`，新增字段 0x0B=1024、0x0C=minPINLength、0x0D=firmwareVersion、0x0E=forcePINChange、0x0F=32、0x10=2、0x13=剩余槽位。
* **状态与存储**：快照 magic 升为 `LKS3`；`MAX_STATE_LEN` 6144 → 3328（凭据表 16→8 槽 + credBlob + 两个 RP 哈希 + 全局计数 + large blob）；`librekey-store` `BANK_PAGES` 32→16（`STORE_BYTES` 8 KiB，单 bank 恰好一个 4 KiB 扇区），CH32V203 代码区 112→120 KiB；板级 `StorageInfo.capacity` 相应改为 8 KiB。
* **测试**：`flows.rs` 新增 4 项（hmac-secret/credBlob/largeBlobKey、权限令牌与超时、largeBlobs 存储、authenticatorConfig）；旧断言更新为 packed 自证明验签与 MAX_CREDENTIALS 相关数值。全部 133 项 host 测试通过；CH32V203 固件 119 024 B（余量 ~3.8 KiB）、ESP32-C3 固件 943 237 B 均构建链接通过。
* **未做/限制**：设备唯一证明证书（basic/packed x5c）与 enterprise attestation；内置 UV 的 0x06/0x07 子命令；individually-attested credential ID（CTAP 2.1 可选，暂缓）。
* **WebAuthn 互操作修正（续）**：`librekey-core` CTAPHID 分片改为规范约定——初始包命令字节 `cmd | 0x80`（如 `0x86` INIT、`0x90` CBOR、`0x81` PING），续包为 7 位 seq（bit7=0）；`CTAPHID_INIT` 请求负载改为规范的 8 字节 nonce（原来多带了 4 字节广播 CID，真实浏览器会得到 INVALID_LEN）；host 模拟器、`CtapBleBridge`（`pack_hid_message`/`device_report`/`link_up`/CANCEL 报告）及测试同步修正；新增 `ctaphid_wire_framing_follows_spec` 回归测试，断言线上字节为 `0x86` INIT 与 `0x81`/seq 续包。

## 原理图工具（`librekey-schematic`：KDL → SVG/PNG）

* 新 host crate `crates/librekey-schematic`（`std`，仅依赖官方 `kdl = 6.7.1`，`default-features = false`；不再自写解析器）：
  * `src/kdl.rs`：调用 `KdlDocument::parse` 适配为内部 `KNode`/`Value` 树；解析错误从 `KdlError.diagnostics` 取 span/message/help，换算成 `KDL parse error at line X, column Y: …`。
  * `src/render.rs`：语义图元渲染 SVG——`panel/rect/text/rows(+row)/pill/line/polyline/circle/dot/arrow/ground/button/resistor/led/pin/wire/anchor/group` 及页头 `title/subtitle/badge/footer`；`pin`/`anchor` 注册命名连接点，`wire "from" "to" via="x,y …"` 自动布正交折线；调色板命名或 `#rrggbb` 直通；箭头 marker 按颜色自动注册；KDL v2 布尔写作 `#true`/`#false`。
  * `src/main.rs`：CLI `render [--out-dir DIR] [--no-png] <file.kdl>…`（写 `<stem>.svg`，默认再用本机 headless Chrome/Chromium 生成 `<stem>.png`；浏览器查找顺序 `$CHROME` → macOS Chrome.app → PATH）与 `check <file.kdl>…`。
* `docs/schematics/`：三张图的源与产物 `ch32v203-ref-schematic`（参考板逻辑连接：电源/USB/按键/LED/OLED/键盘/Flash 分区）、`esp32c3-devkit-schematic`（USB Serial/JTAG、BOOT、天线/BLE、安全策略、分区表双 bank）、`architecture-overview`（软件 + 板级分层）——各含 `.kdl`/`.svg`/`.png`，KDL 根节点统一 `style="pixel"`（文档渲染用 8-bit 像素风）；旧 Python 脚本已删除；格式与 CLI 见 [`schematics/README.md`](schematics/README.md)。
* 测试：`librekey-schematic` 7 项单测（KDL 适配/错误 3 + SVG 渲染/pin/wire/错误 4）+ 1 项集成测试（渲染 `docs/schematics/*.kdl` 回归）。
* `just schematics`：一次性重新渲染全部 KDL 到 SVG + PNG。
* 视觉样式（`src/theme.rs`）：7 套主题 `paper`（Datasheet，默认）、`blueprint`、`dark`、`mono`、`pinout`、`sketch`、`pixel`，别名 `datasheet/default/blue/drafting/slate/night/print/monochrome/bw/poster/colorful/tag/sipeed/handdraw/handdrawn/hand/doodle/notebook/8bit/8-bit/pixelart/pixel-art/nes/retro/arcade`；KDL 根节点 `style="…"`（或 `theme="…"`）选择，`grid=#false`/`terminals=#false` 可关闭网格与引脚焊盘。深色主题把 `*-50/100` 映射为深色底纹、`*-800/900/950` 映射为浅色前景，同一份 KDL 无需改色。版式：20/100 px 网格、外图框与四角标记（paper/blueprint/mono）、页眉强调条+双色分隔线、面板柔和投影+标题色条（跟随 `stroke` 或 `accent`）、pin 外端点焊盘置于连线之上、pill 使用主题面板底色。
* Pinout 海报风（`Theme::poster`，主题 `pinout`）：橙色实心圆角标题横幅 + 白底深描边橙字 badge；`pin` 名称画成淡蓝圆角 chip（`#e8f1fb`/`#9ec5e8`），`note` 按 `note-color` 渲染为粉彩标签且宽度自适应；`pill` 中 `3V3`/`5V`/`VCC`/`VBUS`/red 为红底白字、`GND` 为深色实心胶囊，其余为粉彩标签；默认关闭网格与图框。
* 手绘风（`Theme::sketch` + `Theme::dots`，主题 `sketch`）：暖纸底 `#fbf8ef` + 点阵网格；非等宽文字用手写字体栈（Hannotate SC / HanziPen SC / Kaiti SC / Bradley Hand …，按系统回退）；渲染器把图形与文字拆为 shapes/labels 两层，图形层套 `filter="url(#rough)"`（`feTurbulence` + `feDisplacementMap` scale 3.6）产生手绘抖动，文字层不受滤镜影响；背景矩形改为直接输出，不参与抖动。
* 8-bit 像素风（`Theme::pixel`，主题 `pixel`）：深靛蓝底 `#0f1020` + NES 风强调色；`grid` 输出 16 px 像素棋盘格 `<pattern id="pixel-checker">`；`rect()` 为 4 px 阶梯缺角 `<path>`（无圆角），圆/点改为方块，pill 方角粗描边，连线方头/斜接，箭头方块化；面板用偏移 5 px 纯黑硬投影；页眉为描边标题牌+硬投影+badge+4 px 分隔条，外框粗描边+四角黄色角标；图形层 `shape-rendering="crispEdges"`，文字用像素字体栈（Press Start 2P / Silkscreen / Pixelify Sans / Courier New … 按系统回退）。
* CLI：`--style NAME` 覆盖单文件样式；`--themes LIST|all` 批量输出 `<stem>-<style>`；`styles` 列出主题；`just schematics-styles` 生成 `docs/schematics/styles/architecture-overview-{paper,blueprint,dark,mono,pinout,sketch,pixel}.{svg,png}` 与 `styles/ch32v203-ref-schematic-{pinout,sketch,pixel}.{svg,png}`。
* 测试：`librekey-schematic` 单测 15 项（KDL 3 + theme 2 + render 10）+ 集成测试 1 项（所有 docs KDL 在 7 种样式下渲染）。

## ARM 架构扩展（STM32F411 + RP2040，本轮）

在保持协议层与板级接口不变的前提下，把硬件支持从 RISC-V 扩展到 ARM Cortex-M，并抽象出跨芯片的 flash 差异：

* **通用 store 抽象（`crates/librekey-store`）**：`PageFlash` 新增两个带默认实现的方法——`erase_size() -> usize`（擦除粒度，默认 256 B）与 `bank_offset(bank) -> usize`（bank 在 store 地址空间中的偏移，默认连续 `bank * 4 KiB`）。`FlashStore` 的 rescan/read_state/flush_page 改用 `bank_offset`；`erase_bank` 按 `erase_size` 步进擦除，保证每个擦除单元只擦一次；`wipe` 先擦活动 bank 再擦两个 bank。新增 host 测试 `separated_sector_banks_erase_once_per_bank` 覆盖"两个 bank 分处不同 4 KiB 扇区、中间留空隙"的 STM32 式布局；ESP32-C3 的 `HwFlash` 补上 `erase_size() = 4096` 后回归通过。
* **STM32F411CE / Black Pill**（`chips/stm32f4` + `boards/stm32f411-blackpill` + `firmware/stm32f411`，target `thumbv7em-none-eabihf`）：Cortex-M4F、512 KiB flash、128 KiB SRAM、USB OTG FS。store 使用 sector 6（`0x0804_0000`）与 sector 7（`0x0806_0000`）两个独立 128 KiB 扇区作为 bank 0/1（`BANK_STRIDE=128 KiB`、`erase_size=128 KiB`，因 F4 大扇区不能两 bank 共用，且写入会擦整个 128 KiB 扇区）；代码链接区限制在前 256 KiB。时钟由 HSI 16 MHz 经 PLL（/8、×192、/8）得到 48 MHz SYSCLK / 48 MHz USB；`embassy-stm32` USB OTG FS 在 PA11/PA12 上跑 64 字节 HID（VID:PID 当时为 `1209:0002`，2026-12-18 起为 `1209:0009`，产品名 "LibreKey Passkey (STM32F411)"）；KEY=PA0（高有效、下拉）、LED=PC13（低有效）；`ButtonPlatform` + `clientPIN`，无键盘/OLED。**F411 无硬件 TRNG**：`Entropy` 用 96-bit 唯一 ID + flash 大小 + 启动抖动经 SHA-256 折叠成 DRBG（`hardware_rng=false`），生产环境需外接噪声源或选用带 RNG 的 F4 型号；`hardware_rng` 字段在 `BOARD_INFO` 中如实标注。
* **RP2040 / Raspberry Pi Pico**（`chips/rp` + `boards/rp2040-pico` + `firmware/rp2040`，target `thumbv6m-none-eabi`）：Cortex-M0+、264 KiB SRAM、2 MiB 外置 QSPI flash。store 放在 flash 末尾 8 KiB（bank 0 `0x1FE000`、bank 1 `0x1FF000`，各占 4 KiB 扇区、`erase_size=4096`），代码区扣掉 256 B boot2 与末尾 8 KiB；`embassy-rp` 初始化（默认 12 MHz 晶振 → 125 MHz），自带 USB 控制器驱动 64 字节 HID（VID:PID `1209:0003`，产品名 "LibreKey Passkey (RP2040)"）；确认键 GPIO15（内部上拉、低有效）、LED GPIO25（高有效）；**RP2040 无硬件 TRNG**：`Entropy` 用外置 flash 的 64-bit unique ID、JEDEC ID 与 32 字节启动抖动作 SHA-256 DRBG 种子（`hardware_rng=false`）。
* **embassy USB driver 版本适配（`vendor/`）**：仓库 USB 栈固定在 embassy git rev `e867f121`（驱动 trait 使用 `EndpointConfig`/`max_burst`/`set_stall`），crates.io 的 `embassy-stm32` 0.6.0 与 `embassy-rp` 0.10.0 仍对旧 driver 0.2 API 实现。为避免拉取 embassy git 的 `embassy-stm32` 及其巨大的 `stm32-data-generated` git 数据仓库，将这三个 crate 从 registry 拷贝到 `vendor/` 做最小 USB glue 适配，并在根 `Cargo.toml` 用 `[patch.crates-io]` 指向本地路径（详见 `vendor/README.md`，不可删）。
* **Host 测试与工具链**：板级 crate 在 host（`cfg(not(target_arch = "arm"))`）构建保留 `BOARD_INFO` 及 `board_info_describes_stm32f411_blackpill` / `board_info_describes_rp2040_pico` 单测；HAL 依赖放在 `[target.'cfg(target_arch = "arm")'.dependencies]`。`just test` 仍为 `cargo test --workspace --exclude librekey-fw-esp32c3 --offline`（ESP32-C3 与 QingKe 的 critical-section restore-state 冲突为既有问题），本轮全部通过。
* **资源占用（release，`opt-level="z"` + LTO）**：STM32F411 ELF 86 604 B（`.vector_table` 408 B + `.text` 83 284 B + `.rodata` 1 620 B ≈ 85.3 KiB，占 256 KiB 代码区的 33%；`.bss` 16 160 B / 128 KiB）；RP2040 ELF 91 252 B（`.boot2` 256 B + `.vector_table` 192 B + `.text` 88 028 B + `.rodata` 1 436 B ≈ 87.6 KiB，远小于约 2 MiB 代码区；`.bss` 16 224 B / 264 KiB）。CH32V203 固件回归构建不受影响。
* **文档与工具**：新增 `docs/stm32f411.md`、`docs/rp2040.md`、`vendor/README.md`；更新 `README.md`、`docs/architecture.md`、`docs/porting.md`；`justfile` 新增 `build-stm32`/`build-rp`/`build-all`/`flash-stm32`/`flash-rp`，将 `ci`/`size`/`package` 扩展到四个固件，`doctor` 检查三个 Rust target；`scripts/package.sh` 可选接收 STM32/RP ELF 并纳入发布包与文档。
* **未做/限制**：RP2350（Cortex-M33，带 TRNG）尚未添加 chip feature/board/firmware；ARM 固件尚未在真实板卡上验收（本机无 probe-rs/硬件），需按两份新文档的 bring-up 清单实测 USB 枚举、clientPIN、持久化与熵源；`vendor/` 三份 crate 在 embassy 官方发布新 driver 对齐版本后可考虑移除。

## ESP32-S3 移植（Xtensa LX7，2026-12-17）

在 ESP32 BLE 大家庭中新增 `esp32s3`（Xtensa LX7，BLE + USB Serial/JTAG）：

* **芯片/板级/固件**：`chips/esp32`、`boards/esp32-devkit`、`firmware/esp32` 新增 `esp32s3` 与 `board-esp32s3-devkit` feature；架构门控由 `riscv32` 扩展为 `any(riscv32, xtensa)`；`CHIP_NAME = "ESP32-S3"`、BLE 设备名 `LibreKey-S3`，编译期断言恰好启用一个芯片 feature。S3 的 USB-OTG 未启用，固件仍以 BLE 为宿主传输、USB Serial/JTAG（GPIO20/19）为日志/配对码控制台，BOOT 为 GPIO0 低有效，默认无 LED（DevKitC v1.0/v1.1 RGB 引脚不同）。
* **KDL 与 board-config**：新增 `boards/esp32s3-devkit.kdl`（8 MiB flash、BLE、USB Serial/JTAG GPIO20/19、BOOT GPIO0、12 KiB storage + 4 KiB bond、just-works）；`librekey-board-config` 增加 `esp32s3` 芯片映射、显示名、目标 `xtensa-esp32s3-none-elf` 与默认板型测试，共 13 个 profile。
* **构建**：使用 esp-rs Xtensa 工具链（`espup install --targets esp32s3`，`cargo +esp`，`-Zbuild-std=core,alloc`）；`just build-esp32s3` / `build-esp32-all` / `build-all` 已接入并自动 source `~/export-esp.sh`；`just check-esp32-all`、`package.sh`、CI 与文档同步加入 S3。ESP32-S3 release ELF 682 552 B（`.text` 459 350、`.rodata` 60 128、`.rwtext*` 38 232、`.data` 9 136、`.bss` 112 292），全 12 个固件构建与宿主测试通过（未上真实硬件）。后续可选：ESP32-S3 USB-OTG HID 变体或自定义 LED 板型。

## ESP32 RISC-V 系列扩展（C2/C3/C5/C6/C61/H2，本轮）

把原来只做 C3 的 ESP32 芯片/板级/固件栈泛化为整个 BLE 能力的 ESP32 RISC-V 系列，芯片由 Cargo feature 选择（必须且只能启用一个，默认 `esp32c3`）：

* **芯片层 `librekey-esp32`（原 `chips/esp32c3` → `chips/esp32`）**：features `esp32c2` / `esp32c3` / `esp32c5` / `esp32c6` / `esp32c61` / `esp32h2`，每个转发到 `esp-hal/<chip>` 与 `esp-bootloader-esp-idf/<chip>`；`CHIP_NAME` 与 BLE `DEVICE_NAME`（`LibreKey-C2/C3/C5/C6/C61/H2`）按 chip cfg 给出；编译期 `const _: ()` 断言恰好启用一个 chip feature。store 几何（4 KiB sector、8 KiB store）、`Entropy`（硬件 RNG）、`HwFlash`、GATT 服务与 `NativeBle` 全系列共用，无需按芯片改代码。
* **板级层 `librekey-board-esp32-devkit`（原 `boards/esp32c3-devkit` → `boards/esp32-devkit`）**：新增同样的六个 chip feature。`Esp32DevkitBoard::new(peripherals)` 现在接管整个 `esp_hal::peripherals::Peripherals`：初始化 flash、读取分区表、定位 `storage` 分区、构造 `ButtonPlatform` 与 `Console`，并返回 `BoardHandles { bt, timg0 }` 给固件，因此 `firmware/esp32/src/main.rs` 完全与芯片无关。按芯片的引脚/控制台映射：
  | 芯片 | 控制台 | BOOT | 参考 devkit flash | `esp-println` |
  | --- | --- | --- | --- | --- |
  | ESP32-C2 | UART0 TX GPIO20 / RX GPIO19 | GPIO9 | 4 MiB | 默认 UART（**不启用** `jtag-serial`，C2 无 USB Serial/JTAG） |
  | ESP32-C3 | USB Serial/JTAG D+ GPIO19 / D− GPIO18 | GPIO9 | 4 MiB | `jtag-serial` |
  | ESP32-C5 | USB Serial/JTAG D+ GPIO14 / D− GPIO13 | **GPIO28** | 4 MiB | `jtag-serial` |
  | ESP32-C6 | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | 8 MiB | `jtag-serial` |
  | ESP32-C61 | USB Serial/JTAG D+ GPIO13 / D− GPIO12 | GPIO9 | 4 MiB | `jtag-serial` |
  | ESP32-H2 | USB Serial/JTAG D+ GPIO27 / D− GPIO26 | GPIO9 | 4 MiB | `jtag-serial` |
  `Console` 在 C2 上用 `Uart<Async>`（UART0），其余芯片用 `UsbSerialJtag<Async>`；`BOARD_NAME`、`BOARD_INFO`（chip name、flash_bytes、console 等）、`READY_BANNER`、`BOOT_GPIO_NAME` 均按芯片生成。板级 host 单测 `board_info_describes_esp32_devkit` 通过（默认 C3）。
* **固件层 `librekey-fw-esp32`（原 `firmware/esp32c3` → `firmware/esp32`，bin `librekey-esp32`）**：六个 chip feature 分别转发 `esp-hal` / `esp-radio` / `esp-rtos` / `esp-alloc` / `esp-backtrace` / `esp-println` / `esp-bootloader-esp-idf` / `librekey-esp32` / `librekey-board-esp32-devkit` 的同名 feature；`main.rs` 改为芯片无关（HAL 时钟 + `Esp32DevkitBoard::new` + `BleConnector` + `NativeBle` + `Router`/`BleSecurityPolicy` 10 ms 循环）。C2 不设置 `clock.ble_lp_clk`（其 `BleLpClkConfig` 无 `Xtal` 常量，esp-hal 自动按晶振算分频），其余芯片设为 `BleLpClkConfig::Xtal`。
* **分区表 `firmware/esp32/partitions.csv`**：`nvs 0x9000/16K`、`phy_init 0xD000/4K`、`factory 0x10000/0x1D0000`（1.8125 MiB）、`storage 0x1E0000/16K`（custom 0x40/0x00），总占用 0x1E4000 < 2 MiB，同时适配 2/4/8 MiB flash；六款固件最大约 720 KiB，均远小于 factory 分区。原 C3 分区表为 2 MiB factory + 0x210000 storage（只适配 4 MiB），已收紧以覆盖 C2 常见的 2 MiB 模块。
* **已解决的编译/链接问题**：
  * **C5/C61 链接报 `prohibited cross reference from '.rwtext.checked' to core::mem::drop::<CacheGuard> in '.text'`**：workspace `opt-level = "z"` 下 LLVM 未内联 esp-hal 的 `CacheGuard` drop，被 `.rwtext.checked` 检查段拒绝；在根 `Cargo.toml` 增加 `[profile.release.package.esp-hal] opt-level = 2` 后 C5/C61 正常链接（其余 crate 仍为 size 优化）。
  * **C2 无 `BleLpClkConfig::Xtal`**：改为 cfg 分支，C2 使用默认自动分频。
  * **UART 引脚 trait 不在 `esp_hal::gpio` 公开路径**：`Console::new_uart` 直接接收具体的 `GPIO20`/`GPIO19` 外设类型。
  * C2 的 `peripherals` 没有 `USB_DEVICE`，`Console` 字段与 `esp-println/jtag-serial` 均按 feature cfg 隔离。
* **构建验证（release，全部成功）**：`riscv32imc` 的 C2/C3 与 `riscv32imac` 的 C5/C6/C61/H2 全部 `cargo build -p librekey-fw-esp32 --release --target <target> --no-default-features --features <chip>` 通过。ELF 文件大小（B）/ `.text` / `.rodata` / `.bss`：C2 559 220 / 397 422 / 59 056 / 103 232；C3 581 584 / 416 690 / 58 416 / 104 104；C5 725 020 / 535 284 / 59 760 / 103 732；C6 708 980 / 521 026 / 59 408 / 103 892；C61 718 968 / 525 642 / 59 344 / 103 704；H2 695 220 / 515 738 / 58 784 / 103 728（`esp-hal` opt-level=2 计入；`.bss` 含 64 KiB heap、trouble-host 资源与 BLE 控制器状态，最小 SRAM 的 C2 272 KiB / H2 320 KiB 均可链接）。
* **工具与文档**：`justfile` 新增 `build-esp32c2/c5/c6/c61/h2`、`build-esp32-all`、`build-esp32c3`（`build-esp32` 别名）、`check-esp32-all`、`flash-esp32-chip <chip> [port]`，`doctor` 增加 `riscv32imac` target 检查，`build-all`/`ci`/`size`/`package` 覆盖 9 个固件，`test` 排除项改为 `librekey-fw-esp32`；`scripts/package.sh` 支持任意 `esp32<chip>=<elf>` 参数，打包所有 ESP32 ELF / merged bin 与 `docs/esp32.md`；`docs/esp32c3.md` 重写并改名为 `docs/esp32.md`；更新 `README.md`、`docs/architecture.md`、`docs/porting.md` 与 `docs/schematics/*.kdl` 并重新渲染（顺带修正 C3 原理图中 bank 大小/分区偏移的错误标注：bank 各 4 KiB、factory 1.8125 MiB、storage 0x1E0000）。
* **未做/限制**：六款均未上真实硬件（本机无 espflash/板卡）；ESP32-C2 的 UART0 控制台需要外接 USB-UART；ESP32-C5 的 BOOT 为 GPIO28、控制台 GPIO14/13，不能与 C3 共用镜像；RP2350 无关。ESP32-H4（预览型号，RV32IMAFC+USB OTG FS）与 ESP32-P4（RISC-V、有 USB OTG 2.0 但无 BLE）未纳入本轮，P4 需另做 USB HID CTAPHID 传输；trouble-host 的 RAM-only 绑定、无 RPA 等既有 BLE 限制仍然存在。


## 安全缺陷分析与加固（2026-12-17，第一至第三批，`a45873b`）

针对 `librekey` 核心协议、状态存储、BLE 与板级代码做了一轮缺陷/架构审查，并分三批落地修复。已知限制与硬化路线图维护在 [`security-limitations.md`](security-limitations.md)。

### 第一批：协议正确性与授权边界
* `respond_ctap_error`：CTAP2 错误统一返回 `CTAPHID_CBOR` + 状态字节，`CTAPHID_ERROR` 只保留传输层错误（`CANCEL` 仍回 `0x2D`）；host 测试桩同步解码，新增 `ctap2_errors_are_cbor_status_responses_not_hid_errors`。
* `getAssertion`：`up=false` 且无 `allowList` 返回 `InvalidOption`；重写 `internal_uv_silent_assertion_verifies_pin_without_touch` 覆盖“无 allowList 拒绝 + 带 allowList 静默 UV”。
* PIN token 绑定颁发协议（协议 1 截断 tag 不能使用协议 2 token）；`getPinUvAuthTokenUsingPermissions` 拒绝未实现权限位（CM/BE）；新增 `pin_token_is_bound_to_issuing_protocol`。
* `authenticatorConfig` 一律要求 `acfg` token、未设 PIN 返回 `PinNotSet`、省略 `rpIds` 不清空白名单；新增 `authenticator_config_requires_pin_and_preserves_rp_whitelist`。
* PIN 失败扣减持久化失败不再忽略（`fail_pin_stage`/`pin_fail_persist`）；setPIN/changePIN 失败回滚内存字段；板载 PIN 新建/修改遵守 `minPINLength`；本地菜单错误写入 `change_pin_result`。
* `large_blobs` 提交失败重载整份快照；`make_credential` 容量预检；`get_info.remainingDiscoverableCredentials` 按空槽计算、`transports` 由 `Platform::transport_mask()` 提供。
* BLE：`secure_link` 要求 `encrypted && authenticated && is_bonded_peer()`；`PairingComplete` 调 `add_bond()` 分配槽位；`do_reset` 置位 `take_reset_performed()`，ESP32 固件调用 `policy.on_reset()`。

### 第二批：密钥生命周期与文档对齐
* `crypto.rs`：新增 `zeroize`；`Drbg` 每 32 字节块 ratchet（`SHA256(key || block || label)`）且 `Drop` 清零。
* `Authenticator` 实现 `Drop`：清零状态私钥/PIN 哈希/device_key、PIN token、key-agreement、待处理私钥与 large-blob 暂存；`clear_pin_token`/`set_key_agreement`/`issue_pin_token` 替换前清零旧值。
* `client_pin`：`SessionKeys` `Drop` 清零；ECDH 共享密钥、解密后的 PIN 与 `pinHashEnc` 用完清零。
* `State::wipe_secrets` 接入 `clear`/`remove_credential`；internal-PIN 模式下 `getInfo` 不再宣称 `authnrCfg`/`largeBlobs`（新增 `internal_mode_get_info_does_not_advertise_token_only_features`）。
* 修正 `README.md`、`docs/architecture.md` 中凭据模型、LKS 快照格式、`Platform` trait、CTAP 错误语义、DRBG/清零描述；新增 `docs/security-limitations.md`。

### 第三批：无状态非驻留凭据（状态格式 `LKS3 -> LKS4`）
* 新增 `crates/librekey-core/src/cred_id.rs`：非驻留凭据（私钥、`rp_id_hash`、credProtect/credBlob flags、credBlob）经 AES-256-CBC（`HMAC(device_key,"librekey-cred-enc-v1")`，随机 nonce 作 IV）加密 + HMAC-SHA256 截断 16 字节 tag（`"librekey-cred-mac-v1"`）封装为 145 字节 credential ID；`unwrap` 校验长度/版本/tag/RP 哈希/字段边界。
* 状态格式 `LKS4`：magic 后新增 32 字节 `device_key`（首次需要时生成并持久化，reset 清零使旧 ID 失效），`MAX_STATE_LEN = 3360`；`MAX_CRED_ID_LEN = 145`，`getInfo.maxCredentialIdLength = 145`。
* `makeCredential`：仅 `rk=true` 占用 8 槽；非驻留注册在 device_key 已存在后不写 Flash；`excludeList` 同时识别驻留凭据与封装 ID。
* `getAssertion`：`allowList`/`excludeList` 改为请求数据内偏移引用（不复制大 ID 到栈）；解码并校验封装凭据，支持 credProtect、credBlob、hmac-secret；所有断言统一使用并提交全局签名计数器。一次断言最多保留 1 个无状态候选（`allowList` 中首个匹配项），驻留匹配不受影响。
* 测试：`cred_id` 单测（加解密往返、密文不泄露明文、逐字节篡改/换密钥/换 nonce 拒绝、零密钥拒绝）；`flows` 新增 `stateless_credentials_lift_slot_limit_and_detect_tampering`（注册 12 个非驻留凭据、逐个断言+验签+credBlob 回读、篡改/错 RP 拒绝、重启后仍有效、reset 后失效）；更新旧断言。
* 文档：`README.md`、`docs/architecture.md`、`docs/security-limitations.md` 同步 LKS4 布局、封装格式、能力与剩余风险。

### 验证结果
* `librekey-core` 15、`host` 43（flows 20 / ui_pin 12 / router 5 / ble_frames 6）、其余 crates 80+ 项测试全部通过。
* `librekey-fw-esp32`、`-ch32v203`、`-stm32f411`、`-rp2040` 四个固件目标 `cargo check` 全部通过；硬件未实测。

### 板载 UI 优化（WYSIWYS / 菜单 / 反馈）
* 触摸确认页改为三行 WYSIWYS：操作标题、RP ID、用户名分行显示（各截断 21 字符），`render_touch(fb, title, rp_id, user)`。
* 设置菜单扩展为 `Change PIN` / `Unpair BLE` / `Factory reset` / `Back`；`Factory reset` 进入二次确认页（`#` 确认、`*` 取消、长按关闭），确认后产生 `MenuAction::FactoryReset`。
* 核心新增 `Authenticator::local_factory_reset()`（有待处理操作时返回 `OperationPending`，成功后置位 `take_reset_performed()`）；CH32V203 固件处理该动作并显示 `RESET DONE` / `RESET FAILED` toast。
* 新增/更新 `librekey-ui` 菜单与渲染测试、`librekey-board` 菜单确认流程测试、`ui_pin::local_factory_reset_clears_pin_and_credentials`；文档同步 `docs/ch32v203.md`、`docs/architecture.md`。
* 追加 UI 细化：长 RP ID 在触摸确认页自动折成两行（各 21 字符，超出显示 `..`）；PIN 输入超过 `max_len` 时不改缓冲区并显示 `Max PIN length` 提示（`PinNotice::TooLong`）。
* 新增 `display::touch_wraps_long_rp_id_with_visible_ellipsis`、`keypad_oled_platform::extra_digit_shows_max_length_notice` 测试；更新 `docs/ch32v203.md`。

### 公共 UI 国际化模块（i18n + 中文点阵字库）
* `librekey-ui` 新增公共模块 `i18n`（`Lang::{En,Zh}`、`Text` 文案枚举、`tr()`、`menu_item()`、`TextBuf` UTF-8 定长缓冲）与 `cjk_font`（12x12 中文子集点阵，79 字，来自 OFL 许可的 Fusion Pixel Font 12px zh_hans，约 2.6 KB Flash）。
* `DisplayBuffer` 支持 ASCII 5x7 与 CJK 12x12 混排：ASCII 步进 6px、汉字 12px，`text_width`/`draw_str`/居中与折行按实际宽度计算；未知汉字回退 `?`。
* 所有屏幕渲染函数改为接收 `Lang` 并输出本地化文案（空闲、WYSIWYS 触摸、PIN、菜单、toast）；菜单项改为 `Change PIN` / `Unpair BLE` / `Language` / `Factory reset`（关闭菜单用 `*` / 长按），选择语言项即切换当前会话语言，`KeypadOledPlatform` 提供 `lang()`/`set_lang()`。
* 生成脚本 `scripts/gen_cjk_font.py`（从 `i18n.rs` 自动收集汉字并栅格化）；文档记录字体许可与再生成方式。
* 新增 `i18n::finishes_without_truncating_and_toggle_round_trips`、`display::cjk_glyphs_draw_with_wide_advance`、菜单语言切换测试。

### 公共国际化模块构建收口（CH32 flash）
* `librekey-ui` 新增 Cargo feature `zh`（默认启用，`librekey-board/ui-zh` 透传）；`zh` 关闭时 `cjk_font` 表与中文文案不编译，`Lang::toggle()` 为 no-op，菜单缩为 3 项（无 Language），渲染路径走纯 ASCII 分支。CH32V203 固件通过 `default-features = false` 关闭 `zh`（其 128 KiB flash 仅剩 120 KiB 代码区），其余固件与测试默认保留中文。
* Flash 收敛：`librekey-ui` 英文文案/字形精简（仅保留 UI 用到的 ASCII 字形与简短提示）、`render_pin` 重试次数改为单位数字、大于 10 位 PIN 溢出标记简化为 `+`、`display` 在关闭 `zh` 时裁掉 CJK 分支；固件侧三个顶层 embassy future 用 `#[inline(never)]` `NoInline` 包装（节省约 0.9 KiB），`firmware/ch32v203/build.rs` 开启 lld `--icf=all`（约 0.4 KiB），`cred_id::wrap` 直接在输出缓冲构造密文。
* CH32 release 链接通过：`.vector_table 1356 + .text 118494 + .rodata 2988 + .data 32 = 122870` 字节（120 KiB 代码区 122880），余量约 10 字节；`cargo test -p librekey-ui`（默认 zh 与 `--no-default-features` 均通过）、`librekey-board`、`librekey-host`、`librekey-core --features memory-storage` 及四个固件 `cargo check` 全部通过。
* 文档：`docs/ch32v203.md` 更新实际英文文案、3 项/4 项菜单差异、`zh` feature 与 CH32 关闭原因及构建命令。

### 尚未实施（详见 `security-limitations.md`）
Flash 快照 MAC/加密/防回滚（需读出保护 + 独立密钥/计数器存储）、状态损坏篡改标志、签名计数器区域拆分（Flash 磨损）、非 ESP32 外部 TRNG 与持续 reseed、BLE bond 持久化与 RPA、签名后验签/故障注入加固与安全启动、设备唯一 AAGUID/attestation 证书。

## 复现命令

```sh
cargo test --workspace --offline --exclude librekey-fw-esp32
just schematics
just schematics-styles
cargo build -p librekey-fw-ch32v203 --release --target riscv32imc-unknown-none-elf --offline
just check-esp32-all
just build-esp32-all    # ESP32-C2/C3/C5/C6/C61/H2 六款固件
cargo build -p librekey-fw-stm32f411 --release --target thumbv7em-none-eabihf
cargo build -p librekey-fw-rp2040 --release --target thumbv6m-none-eabi
just build-all          # 九个固件一次构建
just package            # 打包 9 个 ELF + 文档
```

## 开发工具（justfile）

* 仓库根目录 [`justfile`](../justfile) + [`scripts/package.sh`](../scripts/package.sh)：`just doctor`（检查 Rust target / probe-rs / wlink / espflash）、`just test`、`just build`（`build-ch32`/`build-esp32`）、`just build-all`（再加 `build-esp32-all`、`build-stm32`/`build-rp`）、`just check-esp32-all`、`just size`、`just package`（生成 `dist/librekey-<version>-<rev>.tar.gz`，含九款 ELF、CH32 BIN/HEX、ESP32 各芯片有 espflash 时的 merged bin、partitions.csv、文档、BUILD-INFO.txt、SHA256SUMS）、`just flash-ch32`（probe-rs download + reset）、`just flash-ch32-wlink`、`just flash-esp32 [port]`（C3，espflash flash --monitor --partition-table）、`just flash-esp32-chip <chip> [port]`、`just flash-stm32`（probe-rs `--chip STM32F411CEUx`）、`just flash-rp`（probe-rs `--chip RP2040`）、`just monitor-esp32 [port]`、`just schematics`、`just schematics-styles`、`just clean`/`clean-dist`。支持 `CARGO_FLAGS="--offline"` 与 `BAUD` 环境变量。`/dist` 已加入 `.gitignore`。
* `just schematics`：重新渲染 `docs/schematics/*.kdl` 为 SVG + PNG（本机未装 rsvg/inkscape 时依赖 Chrome headless）；`just schematics-styles` 重新生成全部样式的架构图与 CH32 pinout 预览到 `docs/schematics/styles/`。
* 已验证：`just doctor`、`just package`（离线构建两个固件；rust-objcopy 生成 CH32 `.bin` 111776 B / `.hex`，SHA256SUMS 校验通过）、`just size`；本机未安装 probe-rs/wlink/espflash，烧录配方只验证了缺工具提示（未上真实硬件）。

## 下一步

1. **ESP32 RISC-V 系列真实硬件验收**：`just flash-esp32`（C3）或 `just flash-esp32-chip esp32c2/esp32c5/esp32c6/esp32c61/esp32h2` 烧录；按 `docs/esp32.md` 的逐芯片清单确认控制台横幅（C2 走 UART0 GPIO20/19，其余走 USB Serial/JTAG）、BOOT 开 60 s 窗口（C5 为 GPIO28）、`LibreKey-<chip>` 广播、Passkey Entry 串口输码、配对加密后 `BLE host connected (bonded, encrypted)`，并用 FIDO2 BLE 客户端走通 `getInfo`/`makeCredential`/`getAssertion`/`reset`。
2. **ESP32 BLE 收尾**：trouble-host 绑定持久化（`BondInformation` 存 `storage` 分区或独立 `bond` 分区）、RPA/IRK 地址轮换、按需接 WS2812 LED / OLED 键盘板（DisplayYesNo Numeric Comparison）；后续可评估 ESP32-H4（RV32IMAFC + USB OTG FS）以及给 ESP32-P4（无 BLE、有 USB OTG 2.0）做 USB HID CTAPHID 端口。
3. **真实硬件验证 + 用户验收**（CH32V203 板级 UI）：按 `docs/ch32v203.md` 的接线与上板清单，确认 PC0–PC6 矩阵键位/极性、PB8/PB9 I2C1 重映射 OLED 地址（0x3C/0x3D 可选）、PA0/PA2 极性；走通 `getInfo`（`uv=true, clientPin=false`）→ 首次设 PIN → 触摸确认 → PIN 验证 → 菜单改 PIN。
4. **P4a 伴生后端落地（硬件）**：在 CH582/CH592 上实现伴生固件（FIDO BLE GATT 服务 + LE Secure Connections + 绑定 Flash + `frame.rs` 协议与 `AckTracker`），主控侧在 `chips/ch32v203` 实现 `CompanionBle`（USART1 + `FrameDecoder` + `BleReportAssembler` + `BleBackend`），固件接入第二链路并把菜单 `Unpair BLE` 占位替换为真实 `unbind_all`。
5. **WebAuthn 真实浏览器联调**：CTAPHID 位约定与 `INIT` 8 字节 nonce 已按规范修正；上真机后用 Chrome/Windows（USB HID）走一遍 WebAuthn 注册/登录（`none`/`packed` 自证明、clientPIN 设 PIN 与 0x09 权限令牌、常驻凭据），确认 `getInfo`/`makeCredential`/`getAssertion` 端到端可用。
6. **ARM 上板验收**：按 `docs/stm32f411.md`（Black Pill，ST-Link + probe-rs）与 `docs/rp2040.md`（Pico，SWD 3/4/5 脚 + probe-rs）的 bring-up 清单验证 USB HID 枚举（`1209:0009` / `1209:0003`）、`getInfo`、clientPIN、键确认与 LED、重启后凭据/PIN 持久化、`authenticatorReset`；确认 128 KiB 扇区擦除耗时与阻断时间可接受。之后补齐硬件随机源（F411 换带 RNG 型号或外接噪声源，RP2040 亦同）并把 `hardware_rng` 恢复为 `true`，再评估 RP2350（Cortex-M33 + TRNG）支持。
7. **P5 高级 UI**：触摸确认界面展示更多 WYSIWYS 信息（用户名、create/get 区分），菜单项可扩展（解绑 BLE 后端、重置提示），英文/中文切换或图标。

## 架构优化：冷热存储分离、损坏锁定与接口收敛（2026-12-17）

* **冷热存储分离**：`State` 新增 `epoch`（LKS5，`MAX_STATE_LEN = 3314`）。全局签名计数与 PIN 重试写入 12 字节热记录（小端：sign_count u32 | pin_retries u8 | reserved [3] | epoch u32），不再每次登录重写整份快照；全量提交递增 `epoch`，`apply_hot` 仅接受 epoch 匹配且重试次数合法的热记录。`Storage` 新增可选热区接口（`supports_hot/write_hot/read_hot/clear_hot`），`MemoryStorage` 与 `FlashStore` 均实现；默认存储为 12 KiB（2 × 16 页 bank + 16 页热区）。热区每页 `LH` 头 + 12 字节 payload + CRC32，按页顺序追加，写满返回 `Full` 后核心做一次全量提交并清空热区（断电/撕裂页回退到上一条有效记录）。
* **芯片几何**：`PageFlash` 增加 `BANK_PAGES` / `HOT_PAGES` / `hot_offset()`，CH32V203 为适配 128 KiB 紧 flash 采用 14 页 bank + 2 页热区（7.5 KiB，代码区 123 392 B）；STM32F411 改用 sectors 5/6 作 bank、sector 7 作热区，RP2040 用顶部 12 KiB，ESP32 仍在 16 KiB storage 分区内（占用 12 KiB）。
* **损坏快照显式锁定**：`Authenticator::new` 加载失败时置 `state_corrupt`，仅允许 `getInfo` / `reset`（及本地 factory reset），其余 CTAP2 命令返回 `PROCESSING`；复位成功后解除锁定。新增 `is_state_corrupt()`。
* **事务提交与接口收敛**：`State::emit` 统一序列化路径（`ByteSink` 含 `SizeSink`/`PageSink`，后者记录写错误并在 finish 返回），`Authenticator::commit_full/persist_hot/commit_state_changes/reload_state` 封装提交与失败回滚；`Origin` 枚举替换 `cid == 0` 哨兵区分宿主与本地操作；`Platform` 拆为 `Rng` + `UiPlatform`（blanket `Platform` 约束）；`Router::drain` 对无链路传输（如 `Other`）直接丢弃，不再误路由到 USB。
* **工程化**：新增 `.github/workflows/ci.yml`（host 测试 + 四芯片固件构建）；core 增加状态/CBOR 确定性随机往返测试，store 增加热区追加/满/撕裂/wipe 测试，host 新增 `storage_resilience.rs`（热区跨重启、损坏锁定、热区满压缩、未知传输输出丢弃）。
* **验证**：`cargo test --workspace --exclude librekey-fw-esp32` 共 160 项全部通过（0 警告）；四个固件 release 构建通过：CH32V203（123 384 B / 123 392 B 代码区，余量约 8 B）、STM32F411、RP2040、ESP32-C3。CH32V203 代码区已接近上限，后续新增功能需先回收代码体积或进一步缩小存储布局。

## ESP32 板载 BLE 配对完善：持久化绑定、IRK/RPA 与解绑（2026-12-17）

* **持久化绑定日志**：`librekey-ble::bond_log` 定义 `BleBond` / `BondData` / `BondFlash` / `BleBondLog`，在 `storage` 分区尾部 4 KiB 扇区（偏移 `STORE_BYTES = 12 KiB`）保存 352 字节 CRC32 快照记录（11 槽追加、满扇区擦除重写、撕裂/CRC 错误回退上一条有效记录）：本地 IRK + 最多 8 个绑定（地址/类型、LTK、可选 peer IRK、安全级别、bonded 标志、序号）。host 单测覆盖往返、满扇区压缩、撕裂/CRC 跳过、替换与最旧淘汰、非法数据拒绝、擦除重启。
* **ESP32 接线**：`HwFlash` 改为共享 `&'static RefCell<FlashRegion>` + base offset 的两个视图（凭证存储 0..12 KiB、BLE 绑定 12..16 KiB）；板级要求 `storage` ≥ 16 KiB，`BoardParts` 新增 `bond_flash`。`ble::run` 启动加载日志（空则用硬件 RNG 生成非零 IRK 并落盘），调用 `enable_privacy(local_irk)` 使用 RPA 广播（默认 15 分钟轮换），把持久化绑定装入 `HostResources<..., 1, 8>` 并发送 `BleControl::BondsLoaded { count }`。
* **配对与解绑流程**：`PairingComplete` 保存新 bond（同 peer 替换、满 8 个淘汰最旧）、与栈内绑定表对齐并上报真实槽位；写盘失败发送 `BleControl::BondStoreFailed`（串口 `LibreKey: BLE bond save failed`）；`BondLost` 不再误报 `Disconnected`；`reset`/`unbind_all` 清空栈、策略位图和持久化扇区，空闲未广播时也会立即处理 `UNBIND`。策略新增 `restore_bonds` / `set_bond_slot` 并在启动时恢复绑定位图。
* **上位机兼容**：保持 librepass `parse_ble_line` 已解析的全部串口行不变，新增两行（`BLE bonds restored`、`BLE bond save failed`）属于未识别行（忽略不影响现有事件流）。
* **验证**：`cargo test --workspace --exclude librekey-fw-esp32` 共 169 项通过；ESP32-C3 release 固件构建通过。真机配对/重启重连/复位解绑仍待与 librepass 联调验收。

## ESP32-C3 LuatOS 适配：DIO 烧录与 UART0 控制台（2026-12-17）

* **DIO 烧录参数**：LuatOS CORE-ESP32-C3 的 GPIO12/13 未接 flash，QIO 会无限重启。`just flash-esp32` 增加 `--flash-mode dio`，`just flash-esp32-chip` 在 chip 为 `esp32c3` 时同样追加，`scripts/package.sh` 的 C3 merged 镜像使用 `--flash-mode dio`；`docs/esp32.md`、`README.md` 与 `firmware/esp32/src/main.rs` 顶部命令同步。
* **C3 双控制台**：`boards/esp32-devkit` 的 C3 `Console` 同时驱动 USB Serial/JTAG（GPIO19/18，官方 devkit）与 UART0（TX GPIO21 / RX GPIO20，LuatOS 板载 CH343），日志双路输出，Passkey Entry 从任意一路接收；USB 写入补齐 `flush_async`（此前短行会卡在 64 字节 FIFO 中不显示），并用 50 ms 超时避免无 USB 主机时阻塞主循环。C5/C6/C61/H2 的 USB 日志也补上 flush；C2 仍为 UART0。
* **验证**：ESP32-C3（以及 C2/其余芯片）release 构建通过，固件代码无警告。`librepass` 的 `crates/librepass-hardware/src/flash.rs` 内置烧录路径目前仍用默认 flash mode，联调前需同样指定 `FlashMode::Dio`（C3）。


## ESP32-C3 LuatOS 状态 LED（2026-12-17）

* **板级驱动**：`boards/esp32-devkit` 新增 `StatusLeds`/`Esp32Leds`：C3 使用 LuatOS CORE-ESP32-C3 的 D4 = GPIO12、D5 = GPIO13（均高电平点亮，初始低电平关闭）；其他芯片为空操作。`BOARD_INFO.peripherals.led` 在 C3 为 `true`，`BoardParts` 新增 `leds`。
* **指示语义**：`firmware/esp32` 每 10 ms 主循环更新：D4 为 1 Hz 心跳（固件运行中）；D5 在空闲时熄灭、发现窗口/广播时 2 Hz 闪烁、BLE 主机连接后常亮、配对提示期间 5 Hz 快闪。策略层新增 `BleSecurityPolicy::is_connected()`（含单测）。
* **验证**：宿主测试全部通过；ESP32-C3/C2/C6 release 构建通过；C3 实机烧录后串口启动日志正常（D4/D5 视觉状态待用户确认）。


## ESP32 BLE 改为无 PIN 的 Just Works 配对（2026-12-17）

* **需求**：LuatOS ESP32-C3 板没有屏幕和键盘，配对不应要求输入 6 位 passkey。
* **改动**：`chips/esp32/src/ble.rs` 将 SMP IO 能力设为 `IoCapabilities::NoInputNoOutput`（LE Secure Connections → Just Works，主机只确认配对，无 PIN）；`fidoControlPoint`/`fidoStatus`/`fidoServiceRevisionBitfield` 的 GATT 权限从 `authenticated` 降为 `encrypted`；`secure_link()` 改为 `encrypted && is_bonded_peer()`。`BleSecurityPolicy` 仍要求 `bonded && encrypted`；`PairingIo`/串口 6 位码输入代码保留给未来的带键盘板。
* **安全权衡**：链路仍加密并绑定，但没有 MITM 认证；首次配对期间无法防御主动中间人。README、`docs/esp32.md`、`docs/security-limitations.md`、`docs/roadmap.md` 已同步说明。
* **验证**：`librekey-ble` 30 项测试通过，C3 固件构建并烧录成功；待主机配对实测（应无 passkey 提示，直接配对成功）。


## ESP32 开发板 KDL 硬件配置（2026-12-17）

* **配置来源**：新增 `boards/*.kdl`（schema-version 1），描述 chip、target、flash size/mode、transports、console（USB Serial/JTAG / UART0）、BOOT 按键 pin/极性、LED pin/极性/角色、peripherals、storage 与 pairing io。新增宿主 crate/CLI `crates/librekey-board-config`，严格校验未知字段、chip/target 匹配、GPIO 冲突、C3 GPIO12/13 LED 必须 `flash.mode "dio"`、芯片与 console 组合以及当前仅支持 Just Works；CLI 提供 `list` / `check` / `field <profile> <field>`。
* **板型清单**：`boards/luatos-core-esp32c3.kdl`（DIO、双控制台、D4/D5 LED，C3 默认）、`boards/esp32c3-devkit.kdl`（无 LED、默认 flash mode），以及 C2/C5/C6/C61/H2 的 `<chip>-devkit.kdl` 保持原引脚与 flash 容量。
* **代码生成与板级**：`boards/esp32-devkit/build.rs` 根据 chip feature 与至多一个 `board-<id>` feature 选择 profile，生成 `OUT_DIR/board_gen.rs`（`BOARD_ID`/`BOARD_NAME`/`CHIP_NAME`/`FLASH_BYTES`/`BOARD_FLASH_MODE`/`BOARD_BOOT_PIN`/`BOARD_BOOT_ACTIVE_LOW`/`BOARD_LED_COUNT`/console/storage/pairing 常量/`READY_BANNER`/`BOARD_INFO` 以及 `board_console!`/`board_boot_pin!`/`board_leds!` 宏）。`boards/esp32-devkit` 去除按芯片硬编码的 `BOARD_NAME`/`BOARD_INFO`/引脚 cfg 分支；`BootButton` 支持 profile 极性，`StatusLeds::none()` 使无 LED 板型编译为空操作，LED 极性也由 KDL 驱动；ESP32 控制台构造器改为泛型引脚以匹配 KDL 生成。
* **Cargo / 脚本**：根 workspace 注册 `librekey-board-config`；`boards/esp32-devkit` 与 `firmware/esp32` 新增 `board-*` features；`justfile` 新增 `boards`/`board-check`/`board-field`，ESP32 构建经 `_esp32-build` 从 KDL 读取 target/feature，`flash-esp32`/`flash-esp32-chip` 从 KDL 读取 `flash.mode`（不再按 chip 硬编码 DIO），支持 `ESP32C3_BOARD=esp32c3-devkit` 等覆盖；`scripts/package.sh` 合并镜像同样从 KDL 查询 flash mode。
* **验证**：`librekey-board-config` 6 项单测 + 板级 crate 2 项单测通过（含 devkit profile）；`just board-check`、`just boards`、`just board-field` 通过；`just build-esp32-all` 六个芯片 release 构建通过，C3 默认与 `ESP32C3_BOARD=esp32c3-devkit` 均构建通过。
* **待联调**：`librepass` 尚未改为读取 `boards/*.kdl`；ESP32-C3 Just Works 主机配对与 LibrePass 端到端联调仍待验证。

## 代码清理与测试拆分（2026-12-17）

* **测试代码独立**：24 个 crate/board 源文件里的内联 `#[cfg(test)] mod tests { ... }` 迁出为同目录独立 `tests.rs`（如 `src/state/tests.rs`、`src/platform/keypad_oled_platform/tests.rs`），源文件只保留 `#[cfg(test)] mod tests;`；私有项仍通过 `use super::*` 访问，测试计数不变。
* **格式化与 lint**：全仓库 `cargo fmt --all`（82 个文件）；修复宿主 8 个 crate 的全部 clippy 警告（0 warning / 0 error），删除死代码 `get_assertion::count_for_rp`、`kdl_tree` 未使用方法；`State::add_credential` 改为返回 `Option<usize>`；`Display::flush` 的 `Result<(), ()>` 保留并加说明性 allow。
* **核心 panic 面收敛**：移除 `authenticator.rs` / `ctap2/client_pin.rs` / `ctap2/large_blobs.rs` 非测试路径的 `unwrap`/`expect`（`handle_confirm` 直接 `take()` pending；`session_keys` 返回已验证的 `(u8, SessionKeys)`；`PinBuffer` 实现 `Clone` 替代重建）。
* **体积与复用**：`crypto::verify_der` 改为 `#[cfg(any(test, feature = "verify"))]`，由 `librekey-host` 显式开启 `verify` feature；新增 `librekey-core::usb` 共享 VID / MAX_POWER_MA / HID report descriptor，三个 USB 芯片层只保留各自 PID、产品名与 `re-export`；新增 `crypto::fold_drbg_seed` 统一 CH32V203 / STM32F411 / RP2040 的 DRBG 种子折叠。
* **体积预算**：CH32V203 release 代码区 123242 B / 123392 B（余量 150 B；清理前基线 123384 B，净减 142 B）；新增 `scripts/check_ch32_size.py`、`just check-size`，CI 在 CH32 固件任务中校验。
* **CI 门禁**：host job 增加 `cargo fmt --all -- --check`、宿主 crate `cargo clippy ... -- -D warnings`、`librekey-board-config check`；固件矩阵从 4 个扩展到 9 个（CH32V203、STM32F411、RP2040、ESP32-C2/C3/C5/C6/C61/H2）；`README.md`、`docs/roadmap.md`、`docs/security-limitations.md` 同步 BLE 绑定持久化 / RPA / Just Works、C3 烧录进展与签名计数现状。
* **验证**：`cargo test --workspace --offline --exclude librekey-fw-esp32`（177 项通过）；CH32V203、STM32F411、RP2040 与 ESP32 六款 release 固件构建通过。


## USB 初始化合并与 KDL 板型推广（2026-12-17）

* **共享 USB 栈 `librekey-usb`**：新增 crate 封装 `embassy-usb` 的 CTAPHID 设备初始化与主循环（`UsbIdentity`、`TransportBuffers`、`run_ctaphid(driver, identity, buffers, router, after_event)`），统一 HID 报告描述符（`librekey_core::usb::HID_REPORT_DESCRIPTOR`）、poll 间隔 1 ms、报文通道与 5 ms tick/on_report 调度；CH32V203 / STM32F411 / RP2040 固件的 `main.rs` 只保留引脚、驱动、身份信息与初始化后钩子，USB 相关代码合并到单一实现。`UiPlatform` 增加默认空实现 `set_time()`，UI 板级平台覆写以驱动屏幕超时。
* **KDL 板型推广**：`crates/librekey-board-config` 支持 `ch32v203` / `stm32f411` / `rp2040` 芯片与命名引脚（`Pin::Gpio(u8)` / `Pin::Named(String)`，如 `PA0`、`GPIO15`），支持多个 `button` 节点、`keypad { rows; cols }`、`i2c-display { bus; scl; sda }`、`entropy { noise }` 以及 USB-only 板型（`bond-bytes 0`、`pairing io "none"`、禁止 console）；校验引脚风格（ESP32 数字 / RP `GPIOx` / CH32·STM32 `Pxy`）、必需按键（confirm，CH32 另需 cancel）、恰好一个 status LED、外设与 keypad/i2c-display/entropy 一致性及全引脚冲突。ESP32 生成内容保持兼容；USB 板型生成 `BOARD_CONFIRM_ACTIVE_LOW` / `BOARD_LED_ACTIVE_HIGH` / `BOARD_CANCEL_ACTIVE_LOW` / keypad 行列常量与导出的引脚宏（`board_flash_pin!`、`board_confirm_pin!`、`board_cancel_pin!`、`board_led_pin!`，CH32 另有 `board_adc_pin!`、`board_noise_pin!`、`board_keypad_pins!`、`board_oled_pins!`）。
* **新增板型与板级接入**：`boards/ch32v203-ref.kdl`、`boards/stm32f411-blackpill.kdl`、`boards/rp2040-pico.kdl`（现共 10 个 profile）；三个板级 crate 新增 `build.rs`、`board-*` feature 并移除手写 `BOARD_NAME` / `BOARD_INFO`，改为 `include!(OUT_DIR/board_gen.rs)`；三个固件 `main.rs` 改用生成宏装配 `Pins`。
* **验证**：`librekey-board-config` 9 项单测（新增 CH32 宏生成、引脚风格/USB 板 console 校验、三款 USB 板默认 profile）；宿主 workspace 测试全部通过、CI 范围 clippy（新增 `librekey-usb`）`-D warnings` 0 警告；CH32V203 / STM32F411 / RP2040 与 ESP32 六款 release 固件构建通过；CH32V203 体积 123220 / 123392 B（余 172 B）。


## RP2350（Raspberry Pi Pico 2）移植（2026-12-17）

* **芯片层 `chips/rp2350`**：`embassy-rp` 启用 `rp235xa`；4 MiB QSPI flash 顶部保留 12 KiB（两个 4 KiB bank + hot log），`HwFlash` 复用 QSPI 驱动；熵源改用 RP2350 硬件 TRNG（`embassy_rp::trng::Trng::blocking_fill_bytes`），不再用 UID/JEDEC/jitter DRBG；USB PID `0x0004`、产品名 `LibreKey Passkey (RP2350)`。
* **板级与 KDL**：新增 `boards/rp2350-pico` 与 `boards/rp2350-pico.kdl`（chip `rp2350`、target `thumbv8m.main-none-eabihf`、flash 4 MiB、confirm GPIO15 低有效、status LED GPIO25 高有效、12 KiB storage、pairing `none`）；`librekey-board-config` 增加 `rp2350` 芯片映射（`BOARD_INFO.chip.hardware_rng = true`、默认 profile `rp2350-pico`），现共 11 个 profile；板级 `Rp2350PicoBoard` 消费 `FLASH`/`TRNG`/`PIN_15`/`PIN_25`，引脚宏来自 KDL 生成。
* **固件 `firmware/rp2350`**：复用 `librekey-usb::run_ctaphid`；RP2350 启动镜像使用 `embassy-rp` 生成的 `IMAGE_DEF` 段，`memory.x` 将 `.start_block` 放在 `0x10000000` 的 512 B `BOOT` 区、向量表从 `0x10000200` 开始（满足 Cortex-M33 向量表对齐与 bootrom IMAGE_DEF 位置要求），FLASH 长度扣除 12 KiB 存储区。
* **构建/CI/文档**：workspace 注册 `librekey-rp2350`、`librekey-board-rp2350-pico`、`librekey-fw-rp2350`；`just build-rp2350` 并纳入 `build-all`；CI 固件矩阵新增 `rp2350`；README、`docs/architecture.md`、`docs/esp32.md` 板型表同步。
* **验证**：`librekey-board-rp2350-pico` 1 项单测、`librekey-board-config` 9 项单测通过；`cargo build -p librekey-fw-rp2350 --release --target thumbv8m.main-none-eabihf --offline` 成功（ELF 84,132 B，首段 `0x10000000` 处为 `IMAGE_DEF` 块，向量表位于 `0x10000200`）。
* **ESP32-S3 / ESP32-P4 评估**：ESP32-S3 需 Xtensa 工具链（本机未安装 `xtensa-esp32s3-none-elf` / espup，无法离线编译验证）；ESP32-P4 为 RISC-V（`riscv32imac` 已安装）且 `esp-hal` 1.3 支持其 USB OTG，但无 BLE 射频，需要新增独立的 USB-HID 固件（`librekey-usb` + `esp-hal` OTG 驱动）及外置 flash 分区布局，暂未开始。

## ESP32-P4（USB HID）移植（2026-12-17）

* **芯片层 `chips/esp32p4`**：ESP32-P4 双核 RV32IMAFC，4 KiB flash 扇区几何；`HwFlash` 复用 `esp-bootloader-esp-idf` 的 `FlashRegion`，熵源使用硬件 RNG（`esp-hal::rng::Rng`），USB PID `0x0005`、产品名 `LibreKey Passkey (ESP32-P4)`。
* **板级与 KDL**：新增 `boards/esp32p4-devkit` 与 `boards/esp32p4-devkit.kdl`（chip `esp32p4`、target `riscv32imafc-unknown-none-elf`、flash 16 MiB、USB HID-only、confirm GPIO35 低有效、status LED GPIO2 高有效、12 KiB storage、pairing `none`）；`librekey-board-config` 增加 `esp32p4` 映射与 USB-only 校验分支，现共 12 个 profile。板级从 16 KiB `storage` 分区（custom `0x40/0x00`）挂载 `FlashStore`，并把 `USB_FS`、GPIO26/27 交还固件。
* **固件 `firmware/esp32p4`**：`esp-hal` 1.3 + `esp-rtos` 0.5，`Usb::new_fs(USB_FS, GPIO27, GPIO26)`（D+/D−）经 `esp_hal::usb::otg::embassy_usb_device::Driver` 接入；因 esp-hal 1.3 USB OTG 实现 `embassy-usb-driver` 0.3，`librekey-usb` 新增 `usb-next` feature 与 `next::run_ctaphid`（基于 `embassy-usb` 0.7），既有 CH32/STM32/RP 固件仍走 `embassy-usb` 0.6 git 固定版本；分区表 `firmware/esp32p4/partitions.csv` 提供 16 KiB storage 分区。
* **构建/CI/文档**：workspace 注册 `librekey-esp32p4`、`librekey-board-esp32p4-devkit`、`librekey-fw-esp32p4`；`just build-esp32p4` 并纳入 `build-all`/`size`/`package`；CI 固件矩阵新增 `esp32p4`（`riscv32imafc-unknown-none-elf`）；`scripts/package.sh` 支持 `esp32p4`/`rp2350` ELF 与 P4 合并镜像；README、`docs/esp32.md`、`docs/architecture.md` 同步。
* **验证**：`cargo build -p librekey-fw-esp32p4 --release --target riscv32imafc-unknown-none-elf --offline` 成功（ELF 约 190 KiB）；P4 target clippy `-D warnings` 通过；`librekey-usb --features usb-next` 宿主 clippy 通过；宿主 workspace 测试全部通过；`just board-check` 12 个 profile 通过。
* **待验证**：ESP32-P4 真机枚举/WebAuthn 联调未做；`boards/esp32p4-devkit.kdl` 的 LED（GPIO2）与按键（GPIO35）引脚为参考板配置，需按实际开发板调整；ESP32-S3 仍缺 Xtensa 工具链（`xtensa-esp32s3-none-elf` / espup），未实现。


## ESP32 非阻塞 Passkey Entry 输入（2026-12-17）

* **问题**：`firmware/esp32/src/main.rs` 的 10 ms 主循环在收到 `BleControl::PairingPasskeyInput` 时直接 `console.prompt_passkey().await`，最长阻塞 30 s；期间 BLE 控制事件、CTAPHID 报告、`Router::tick` 与 LED 全部停摆。
* **状态机**：`boards/esp32-devkit` 抽离纯逻辑 [`PasskeyEntry`] / [`PasskeyInput`] / [`PasskeyPoll`]（6 位数字、回车提交、退格、30 s 超时、不完整回车重置），host 可直接单测；设备端 `Console::begin_passkey_prompt()` 只打印提示并返回状态，`Console::poll_passkey()` 每个循环 tick 以零时长 race 检查串口输入（USB Serial/JTAG / UART0 双控制台规则不变），不再 await 输入。
* **主循环接线**：`device_loop` 维护 `Option<PasskeyEntry>`，每 tick 先推进一次并处理 `Complete`/`Cancelled`（分别调用 `ble.pairing_passkey(code)` / `ble.pairing_io(PairingIo::Reject)`），同时继续处理 BLE 控制事件、`Router::on_report`/`tick`、响应排空与 LED；仅在 policy 实际返回 `KeyboardOnly` 时启动提示，锁定/拒绝策略不会误弹输入；断开/配对完成/失败时清除活动提示。
* **新增测试**：`boards/esp32-devkit/src/tests.rs` +2（6 位输入含退格、不完整回车重置与 30 s 超时），板级测试 2 → 4。
* **文档同步**：`docs/esp32.md` 更新 Passkey Entry 流程；`docs/stm32f411.md`、`docs/porting.md`、`docs/security-limitations.md` 修正 STM32 代码区为 128 KiB（sectors 0..4）并明确 128 KiB 扇区同步擦除阻塞 USB 是当前 F411CE 硬件布局下的已接受限制。
* **验证**：`cargo fmt --all -- --check`；host 测试 190 项通过；宿主 clippy `-D warnings`；board-config check；ESP32 七款 release 构建通过；`just build-all` 12 个固件目标通过（CH32V203 123114 / 123392，余 278 B）。


## USB 传输循环单源化（2026-12-17）

* **背景**：`librekey-usb` 为 `embassy-usb` 0.6（CH32V203 / STM32F411 / RP2040 / RP2350）与 0.7（ESP32-P4）维护两条 `run_ctaphid`，此前把“主机报告队列 + 5 ms Router tick + 响应排空”的循环逐行复制在 `lib.rs` 与 `next.rs`。
* **实现**：在 `lib.rs` 抽出 `ctaphid_loop!` 宏，统一 packet 队列、HID reader 防取消读写、`Router::on_report/tick`、`after_event` 与 `next_packet` 排空逻辑；两个模块只在描述符/配置构建（0.6 的 `UsbIdentity::usb_config` 与 0.7 多出的 `interface_name` 字段）和 `ReadError/EndpointError` 路径上不同。先用泛型 trait 尝试共享时 CH32V203 固件增大越界，改为宏展开保证生成代码与原先逐字一致，CH32 体积回到 123114 / 123392 B（余 278 B）。
* **验证**：`librekey-usb` 默认与 `--features usb-next` 两种配置 clippy `-D warnings` 均通过；`just build-all` 12 个固件目标通过（含使用 `usb-next` 的 ESP32-P4）。


## 时间换算去 64 位除法与 CH32 体积回收（2026-12-17）

* **定位**：用 `llvm-objdump` 反汇编 CH32 release 固件发现 `compiler_builtins::u64_div_rem`（约 950 B）仍被 `Instant::as_millis()` 以及 `KeypadOledPlatform` 的 LED 闪烁相位 `(now_ms / 80|120|400).is_multiple_of(2)` 引用；RV32 在 `opt-level = "z"` 下把 64 位常量除法/取模降级为 `__udivdi3`/`__umoddi3` 调用而不是内联指令序列。
* **实现**：新增 `librekey-core/src/time.rs`：`div_mod_u64_u32` 将 64 位被除数拆成 32 位块，仅用 RV32M 的 32 位 `divu` 得到精确商与余数（覆盖完整 u64 范围），在其上提供 `ticks_to_ms` 与 `blink_even`；`librekey-usb::now_ms`、CH32/RP2040/RP2350/STM32F411 板级 `now_ms`、ESP32 固件/板级控制台时间调用统一改用 `Instant::as_ticks()` + `ticks_to_ms`；`KeypadOledPlatform` 三处与 ESP32 固件三处 LED 闪烁相位改用 `blink_even`；`PinEntry::wipe` 对 `len` 使用 `write_volatile`。
* **结果**：CH32V203 代码区从 `123 114` 降到 `122 164` B（上限 123 392，余量 `278 B → 1 228 B`，净省 950 B）；其余 11 个固件目标体积也同步受益或持平。
* **验证**：`cargo fmt --all -- --check`；host 测试 191 项（新增 `librekey-core::time` 随机/边界对照 `u64 /` 与 `%` 单测）；宿主 clippy `-D warnings`；board-config 13 个 profile 校验；`just build-all` 12 个固件目标通过。

## nRF52840 / CH32V307 / CH32V208 移植（2026-12-17）

* **nRF52840（Cortex-M4F，1 MiB flash，USB HID + 硬件 RNG）**：新增 `chips/nrf52840`、`boards/nrf52840-dongle`（`boards/nrf52840-dongle.kdl`：PCA10059 SW1 P1.06 低有效、LD1 P0.06 低有效、20 KiB store）、`firmware/nrf52840`。crates.io `embassy-nrf` 0.11.0 复制到 `vendor/embassy-nrf` 并打最小 USB-driver shim（`EndpointConfig`、`max_burst`、`direction()`、`set_stall/is_stalled`，移除未用的 `embassy-usb-synopsys-otg` optional 依赖）；`Config::default()` 设 `hfclk_source = ExternalXtal`（USB 48 MHz 时钟），LFCLK 保持 InternalRC（RTC1 tick 32 768 Hz）；`Driver::new(p.USBD, Irqs, &SoftwareVbusDetect::new(true, true))`；`Entropy` 基于 `embassy_nrf::rng::Rng::new_blocking(p.RNG)`；`HwFlash` 基于 NVMC（`erase_size` 4 KiB，逻辑页 256 B，`STORE_OFFSET = 1 MiB - 20 KiB = 0xFB000`）；`memory.x` 由 `build.rs` 复制到 `OUT_DIR` 并加 `link-search`；ARM 专有依赖移入 `[target.'cfg(target_arch = "arm")'.dependencies]` 避免宿主测试 `critical-section` 冲突；PID `0x0008`。
* **CH32V307（QingKe V4F，RV32IMAFC，480 KiB flash，USB OTG FS HID + 硬件 TRNG）**：新增 `chips/ch32v307`、`boards/ch32v307-devkit`（`boards/ch32v307-devkit.kdl`：参考 openCH-CH32V307，KEY PA0 高有效、LED PE11 低有效、20 KiB store）、`firmware/ch32v307`（`riscv32imafc-unknown-none-elf`）。`ch32-hal::otg_fs::Driver::new(p.OTG_FS, p.PA12, p.PA11, &mut ep_buffer)`（3 × 64 B `EndpointDataBuffer64`，中断 `OTG_FS`）；`Entropy` 使用硬件 TRNG（`RngIrqs`，`blocking_next_u32`；原设计在持续故障时回退到 UID+flash 种子 DRBG，2026-12-18 起移除该回退，TRNG 连续 32 次读取失败即停机，见下文 2026-12-18 条目）；store 放进零等待 `USR_1` 顶部（`STORE_OFFSET = 256K - 20K = 241664`，16 页 bank/hot/large-blob）；PID `0x0007`。
* **CH32V208（QingKe V4C，RV32IMC，128 KiB flash，USB HID；BLE 射频未驱动）**：新增 `chips/ch32v208`、`boards/ch32v208-devkit`（`boards/ch32v208-devkit.kdl`：PA0 高有效、PC13 低有效、7.5 KiB 紧凑 store）、`firmware/ch32v208`（`riscv32imc-unknown-none-elf`）。复用 `ch32-hal::usbd`（PA11/PA12，中断 `USB_LP_CAN1_RX0`）；无硬件 TRNG，沿用 UID + 启动抖动的 `fold_drbg_seed` + `Drbg`；PID `0x0006`；WCH BLE 栈无 Rust 支持，固件只做 USB HID。
* **板级配置与共享层**：`librekey-board-config` 注册三款芯片（`chip_has_hardware_rng`：ch32v307/nrf52840 为 true，ch32v208 为 false；`chip_target`；`default_board_id` nrf52840 → `nrf52840-dongle`；nRF 引脚风格 `P0.xx ≤31` / `P1.xx ≤15`；`Pin::peripheral()` 将 `P0.06` → `P0_06`；`board_flash_pin!` 在 nrf52840 展开为 `$p.NVMC`；KDL `parse_pin_value` 允许 `.`）；`librekey-usb::now_ms` 与三个新板 `now_ms` 改为通用 u64 tick 换算（不再要求 `TICK_HZ % 1000 == 0`）。16 个 KDL profile 校验通过。
* **集成**：workspace 注册 7 个新 crate；`justfile` 新增 `build-ch32v208/build-ch32v307/build-nrf52840`、`flash-ch32v208/flash-ch32v307/flash-nrf52840`、`check-size-ch32v208/check-size-ch32v307`，并接入 `build-all`/`size`/`package`/`package-only`；`scripts/package.sh` 白名单与 docs 拷贝列表、BUILD-INFO target 行同步；CI 固件矩阵新增 ch32v208/ch32v307/nrf52840，CH32 尺寸预算 step 覆盖三款 CH32；README、`docs/architecture.md`、`docs/roadmap.md`、`vendor/README.md` 更新并新增 `docs/ch32v208.md`、`docs/ch32v307.md`、`docs/nrf52840.md`。
* **验证**：三款 release 固件构建通过（CH32V208 112 330 / 123 392 B，余 11 062 B；CH32V307 116 588 / 241 664 B，余 125 076 B；nRF52840 `.text` 80 044 + `.rodata` 1 628 + `.data` 24 B）；宿主全量测试 `cargo test --workspace --offline --exclude librekey-fw-esp32` 通过；`just board-check` 16 个 profile 通过。
* **待验证/后续**：三款板卡真机 USB 枚举、clientPIN 注册/断言与闪存持久化未验证；CH32V208 与 nRF52840 目前 USB-only，BLE 传输（WCH 控制器 / nRF `nrf-sdc` + `trouble-host`）留待后续；CH32V208 引脚/熵源、nRF52840 板型引脚（PCA10059 或 SuperMini 克隆）需按实际板调整；nRF52840 依赖 32 MHz 晶振（`ExternalXtal`），无晶振廉价板需改 LFCLK/HFCLK 配置。

## NFC / ISO 7816-4 APDU 传输逻辑层（2026-12-17）

* **背景**：对应 CTAP 2.2 §11.3（ISO7816 / ISO14443 / NFC）。NFC 不使用 CTAPHID 分片，CTAP2 命令字节 + CBOR 直接放进 ISO 7816-4 APDU；此前仓库只有 USB/BLE 两条 CTAPHID 链路，NFC 仅在设计文档中“预留”。按先做 backend-agnostic 纯逻辑层、再决定 NFC 硬件的路线先落地协议层。
* **新 crate `crates/librekey-nfc`**（`no_std`、无 alloc、零依赖，与 `librekey-ble` 同风格；`src/{apdu,server,client}`，测试拆在同目录 `tests.rs`）：
  * `apdu`：`AID = A0 00 00 06 47 2F 00 01`；ISO 7816-4 短/扩展 APDU 解析（case 1/2/3/4）与编码：`SELECT`（`00 A4 04 00`）、`NFCCTAP_CONTROL END CTAP_MSG`（`80 12 01 00`）、`NFCCTAP_MSG`（`80 10 P1 00`，P1 bit `0x80` = 支持 GETRESPONSE）、`NFCCTAP_GETRESPONSE`（`80 11 00 00`）、`GET RESPONSE`（`00 C0 00 00 Le`）、`CLA=0x90` chaining 块；`sw_more_data`、`encode_response`；`ApduError`。
  * `server::NfcServer`（`MAX_MSG=1024`）：SELECT 返回 `"FIDO_2_0"`（仅 CTAP2；错误 AID `6A82`）、END CTAP_MSG 取消选择后忽略 CTAP 命令（`6985`）；短 APDU 命令 chaining（`90 10 ...` 累加，末块 `80 10` 继续），链溢出/空块/非法 P1P2 拒绝，链停顿 `CHAIN_TIMEOUT_MS=1000 ms` 丢弃；短响应超 256 字节自动 `61XX` 分块（`GET RESPONSE` 同时接受 CLA `0x00`/`0x80`），扩展请求整包扩展响应；同步 `respond()`、异步 `respond_status()`（`9100`，要求 P1 bit7 否则 `GetResponseUnsupported`）+ `finish()`；`PENDING_TIMEOUT_MS=30 s` 无活动清理、`tick()`/`reset()`（RF 场丢失）；`request()` / `request_extended()` / `getresponse_supported()`。
  * `client::NfcClient`（宿主测试/工具）：`select()` 校验版本串（`FIDO_2_0`/`U2F_V2`）、`begin_message()` 自动选择短 APDU / `0x90` 命令 chaining（240 B 块）/ 扩展 APDU、`feed()` 自动续发链块、`9100` → `NFCCTAP_GETRESPONSE` 轮询（`last_status()`）、`61XX` → `GET RESPONSE` 重组、`RESPONSE_TIMEOUT_MS=30 s`（含边界）；统一 `NfcError`（`Status(u16)`、`Timeout`、`InvalidState` 等）。
  * 状态数据说明：`9100` 状态数据按规范视为不透明字节（最多 4 B），提供约定常量 `STATUS_PROCESSING=[0x01]`、`STATUS_UP_NEEDED=[0x02]`；未接 Router（`Router` 目前只消费 CTAPHID 帧，NFC 需直接 CTAP2 入口，见 `docs/nfc-transport.md` 第 4 节）与任何 NFC 硬件。
* **文档/工程**：新增 [`nfc-transport.md`](nfc-transport.md)（协议表、crate API、测试清单、Router 集成计划、硬件待定项）；README 仓库结构/测试命令、CI host clippy 列表、`Cargo.toml` workspace members 登记；`Cargo.lock` 仅新增本 crate（无第三方包）。
* **验证**：`cargo fmt --all -- --check`；`cargo clippy -p librekey-nfc --all-targets --offline -- -D warnings` 0 警告；`cargo test -p librekey-nfc --offline` 29 项通过；`cargo test --workspace --offline --exclude librekey-fw-esp32` 全量 226 项通过。


## CH32V307 + PN532 NFC 板（2026-12-17）

* **驱动 `crates/librekey-pn532`**（`no_std`、零依赖）：`frame.rs`（PN532 标准帧/扩展帧编解码与 ACK 状态机，修正 ACK 尾部判定）、`commands.rs`（GetFirmwareVersion/SAMConfiguration/SetParameters/TgInitAsTarget/TgGetData/TgSetData 编解码）、`target.rs`（ISO14443-4 Type A PICC target 状态机：ATQA `04 00`、SAK `0x20`、`PARAM_ISO14443_4_PICC=0x30`、258 字节扩展 APDU、释放前先回 ACK、超时退避重试）。
* **NFC 栈接入**：`librekey-nfc` 新增 `NfcService`/`CtapBackend`/`NfcStep`（SELECT 自动 `nfc_tap`、同步直接 respond、异步 `9100 STATUS_UP_NEEDED` + `tick` 轮询、无 getresp 支持回 `6985`、release cancel/reset）；`librekey-core` 新增 `TransportId::Nfc`、`Router::{on_nfc_ctap,note_nfc_tap,poll_nfc_response,cancel_nfc}`、`try_nfc_confirm`（120 s 贴场窗口，仅确认 NFC-origin pending，不影响 USB）、`getInfo` transports 输出 `"nfc"`、UI `[NFC]` 标签；host 新增 `tests/nfc.rs` 4 项集成测试。
* **板级/固件**：`librekey-board-config` 支持解析/校验/生成 `nfc { controller bus tx rx baud }`（仅 ch32v307 + pn532 + uart，引脚冲突检查）并扩展 `Transports.nfc`；新增 `boards/ch32v307-pn532.kdl` 与板 crate（USART3 PB10/PB11 115200 8N1，`Pn532Uart: ByteIo`，`TRANSPORT_USB | TRANSPORT_NFC`）；`firmware/ch32v307` 拆分 `devkit`/`pn532` feature，`run_pn532` 在 CTAPHID 循环 `after_event` 中驱动 `NfcService::tick` 与 `Pn532Target::poll`。
* **工具/文档**：`justfile` 新增 `build/check-size/flash-ch32v307-pn532`（独立 `target/ch32v307-pn532/`）；原理图 `docs/schematics/ch32v307-pn532-schematic.kdl` + SVG/PNG；更新 `docs/ch32v307.md`、`docs/nfc-transport.md`、`README.md`、`docs/schematics/README.md`、CI clippy 包列表。
* **验证**：`cargo test --workspace --offline --exclude librekey-fw-esp32` 252 项通过；host/板级 clippy `-D warnings` 0 警告；`cargo fmt --all -- --check`；CH32V307 devkit release 115 850 / 241 664 B，pn532 release 122 990 / 241 664 B。真机 NFC/WebAuthn 联调待做。

## 质量评审后的改进（2026-12-18，第一轮已验收）

任务清单、验收标准与验收记录在 [`improvement-plan.md`](improvement-plan.md)，评审基线为提交 `d926aea`。两条线并行：A 路改协议核心（`crates/**`），B 路改文档、工具链与移植。本节记录两条线写入工作区的改动。**A、B 两路均已通过验收（工作树的干净副本 + 全新 target 目录）；均未在真机上验证，也没有与真实 WebAuthn 客户端互通。改动已提交：A 路为 `824a2ef`，B 路为紧随其后的一个提交。**

### B 路：已验收；两项待所有者决策（D10、D11）

* **许可**：新增 `LICENSE-MIT` 与 `LICENSE-APACHE-2.0`，与各 crate 清单声明的 `license = "MIT OR Apache-2.0"` 一致；README 末尾新增「License」一节。
* **CI**（`.github/workflows/ci.yml`）：工作流加 `permissions: contents: read`；Rust 工具链固定为 `1.100.1`；固件矩阵每项在构建前运行 `cargo clippy … -- -D warnings`（rp2040 / rp2350 仅放行 vendored `embassy-rp` 发出的 `deprecated`、`unstable_name_collisions` 两条 rustc 警告）。仓库没有远端，CI 从未执行过，这些步骤还没有在 GitHub 上跑过。
* **clippy**：固件矩阵目标全部通过 `clippy -D warnings`。CH32V203 原有的两条 lint（`type_complexity`、`field_reassign_with_default`）由 A 路修复。验收时在干净副本上复跑了 10 个非 Xtensa 目标，ESP32-S3 用 `esp` 工具链单独复跑。
* **工具链固定**：`rust-toolchain.toml` 写好后又移除。在本机它让 rustup 另装一份不带交叉 target 的 `1.100.1`（约 1.3 GiB），随后所有交叉构建都因找不到 `core` 而失败。固定只落在 CI 里。
* **USB PID**：STM32F411 由 `0x0002` 改为 `0x0009`，不再与 CH32V203 共用。
* **CH32V307 熵源**：移除「TRNG 持续故障时回退到 UID 种子 DRBG」的路径。现在连续 32 次读取失败即 `panic!`；固件用 `panic_halt` 且没有看门狗，设备停止响应直到重新插拔。故障路径未在真机上触发过。
* **脚本**：macOS 自带 bash 3.2 在 `set -u` 下展开空数组会报 unbound variable，`scripts/package.sh` 的五处展开已加保护。
* **注释与文档**：CH32V203、CH32V208、STM32F4、RP2040 四个芯片 crate 的 `Entropy` 注释不再声称会混入新抖动（`reseed` 没有调用方）；STM32F411 固件注释不再把熵源称作 TRNG。README 的快照版本、CTAPHID 命令集、固件数量、镜像大小、许可位置、RP2350 条目与断链已按代码改正。`docs/security-limitations.md` §2 补上 CH32V208，并写明 `gather_timing_jitter` 是在确定性代码周围读定时器——这是读代码得出的结论，没有在硬件上测过。`docs/ch32v307.md`、`docs/architecture.md`、`docs/roadmap.md` 同步熵源回退的移除。
* **依赖审计**：`cargo audit` 报 1 项漏洞（`crypto-bigint` 0.5.5，RUSTSEC-2026-0387，经 `p256` / `ecdsa` / `elliptic-curve` 引入）与 7 项警告。按约定没有升级依赖，也没有把审计加进 CI，待决策。

### A 路：已验收的改动

每项都有对应测试；实现与验收记录见 [`improvement-plan.md`](improvement-plan.md)。

* **A1**：`clientPIN` 的 `getPinToken`（0x05）与 `getPinUvAuthTokenUsingPinWithPermissions`（0x09）不再要求 `pinUvAuthParam`，只在它出现时校验。
* **A2**：clientPIN 模式下 `getInfo` 声明 `pinUvAuthToken`，内置 PIN 模式下不声明。
* **A3**：无屏设备的 `authenticatorReset` 在上电 10 s 后返回 `NOT_ALLOWED`（0x30）。新增 `Platform::has_display()`，返回 `true` 的平台不受此限。
* **A4**：连续 3 次 PIN 校验失败后返回 `PIN_AUTH_BLOCKED`（0x34），直到 `Authenticator` 重建。
* **A5**：广播 CID 上的 CTAPHID `CANCEL` 不再被应答，改为取消同一传输上待处理的请求。
* **A6**：CTAPHID INIT 能力字节改为 `0x0D`（WINK | CBOR | NMSG）。
* **A7**：0x09 的 `permissions` 忽略 CTAP 2.1 未定义的位；已定义但不支持的位（`cm`、`be`）仍返回 `UNAUTHORIZED_PERMISSION`（0x40）。
* **A8**：扩展输入的值总会被消费：数字或 `null` 这类非布尔简单值返回 `CBOR_UNEXPECTED_TYPE`（0x11），字符串或容器视为未请求该扩展，其后的扩展照常解析。
* **A9**：`crypto/tests.rs` 新增 SHA-256、HMAC-SHA-256（RFC 4231）、AES-256-CBC（SP 800-38A）、HKDF（RFC 5869）、ECDSA P-256/SHA-256（RFC 6979）向量，以及用 OpenSSL 独立计算的 ECDH 与 CTAP 协议 2 派生密钥。验收时这 32 个向量又用 Python 标准库、纯 Python 的 P-256 实现和系统 OpenSSL 全部复算了一遍。
* **A10**：新增 `crates/librekey-host/tests/flash_store_flows.rs`，在真实的 `FlashStore` 加 NOR 语义假闪存上跑 PIN、注册、断言、重启与重置流程。
* **A11**：两个快照 bank 都没有完整记录且至少有一页 CRC 校验失败时，设备进入 `state_corrupt` 锁定（只允许 `getInfo` 与 reset），不再静默当作全新设备。首次提交被打断且页面 CRC 完好的情况仍视为全新设备。
* **A12**：A1–A11 之后 CH32V203 镜像超预算 24 B；合并重复的 HMAC 构造与 COSE 公钥解析后回到 123 312 / 123 392 B（余 80 B）。余量很薄：再往 CH32V203 加功能之前需要先腾空间。

### 注意

* 总览表与「资源占用」各节里的固件体积是当次增量构建的测量值。评审发现 `target/` 里的陈旧产物会让增量构建出来的 CH32V203 镜像比真实镜像小 574 B，因此体积预算只认干净构建。
* 干净构建的固件体积（2026-12-18 验收）：CH32V203 123 312 B、CH32V208 112 992 B、CH32V307 115 178 B、CH32V307+PN532 122 360 B（预算分别为 123 392 / 123 392 / 241 664 / 241 664 B）。
* 「最新测试计数」已更新为验收时的 269 项。
* 评审确认的硬件/架构遗留项（真实熵源、看门狗、USB 时钟源等）没有排进本轮，见 [`improvement-plan.md`](improvement-plan.md) 的 Deferred 一节。
