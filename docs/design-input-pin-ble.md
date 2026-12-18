# 设计：输入确认、PIN 输入与 BLE 传输架构

本文是 LibreKey 在"纯 USB HID + 单按键 UP + 主机侧 clientPIN"之上的扩展设计，覆盖：

* **输入确认（UP / UV 确认）**：带上下文的人机确认（屏幕/按键/LED），防钓鱼、可拒绝、可取消；
* **PIN 输入**：设备端内置 PIN（内置键盘/触摸 + 显示）与现有 host 侧 `clientPIN` 共存；
* **BLE 传输**：CTAP2 over BLE 的协议栈分层、硬件路线、配对安全、与 USB 的并发仲裁。

本文只定义架构与接口，不改变当前已经通过测试的协议行为；分阶段落地计划见第 9 节。

---

## 1. 目标与约束

| 约束 | 说明 |
| --- | --- |
| 核心可移植 | `librekey-core` 保持 `no_std`、无 allocator；所有 UI/传输都通过 trait 接入 |
| 芯片资源 | 当前主控 CH32V203RBT6：128 KiB Flash（93 KiB 已用代码 + 16 KiB 凭据存储）、64 KiB SRAM（bss 约 9 KiB）；C8T6 仍不在支持范围 |
| 无硬件 TRNG | 熵源约束不变（UID + ADC 噪声 + 抖动 → SHA-256 DRBG） |
| 协议正确性优先 | 内置 PIN 的行为必须符合 CTAP2 的 `uv` 语义；BLE 必须满足 FIDO BLE 传输绑定的安全要求 |
| 单用户确认上下文 | 同一时刻只允许一个"等待用户"的操作，避免跨传输/跨通道钓鱼 |

---

## 2. 总体分层

当前 `Authenticator<S, P>` 把 CTAPHID 分帧（通道表、rx/tx 缓冲、pending）和 CTAP2 引擎揉在一个结构里。多传输 + 富 UI 需要把它拆成三层：

```
+--------------------+   +---------------------------+   +--------------------+
|  USB HID (64B)     |   |  BleBackend (二选一)      |   |  NFC / 预留        |
|                    |   |  - companion: UART/SPI <->|   |                    |
|                    |   |    BLE 伴生 MCU (GATT)    |   |                    |
|                    |   |  - native: 片上 BLE 协议栈|   |                    |
+---------+----------+   +-------------+-------------+   +---------+----------+
          |                            | 64B CTAPHID 包              |
+---------v----------+   +-------------v-------------+   +---------v----------+
| CtapHidLink (Usb)  |   | CtapHidLink (Ble)         |   | CtapHidLink (...)  |
|  通道表 4 / rx 1KB |   |  通道表 4 / rx 1KB        |   |  (按需)            |
|  tx 768B / keepalive|  |  tx 768B                  |   |                    |
+---------+----------+   +-------------+-------------+   +---------+----------+
          |  (TransportId, CID, cmd, payload)                   |
          +--------------------------+--------------------------+
                               v
+--------------------------------------------------------------+
| Router / Session                                             |
|  - 每 transport 的 Link 调度；inbound 队列                   |
|  - pending 归属 (transport, cid)；响应回原 link              |
|  - 跨传输 CANCEL / busy / 优先级策略                         |
+------------------------------+-------------------------------+
                               v
+--------------------------------------------------------------+
| CTAP2 Engine (原 Authenticator 去掉分帧后的部分)             |
|  命令分发、credential/PIN 状态、Pending 操作、pin_token、     |
|  last_assertion；通过 Storage / Platform / Clock 解耦         |
+-------------+--------------------------------+---------------+
              |                                |
+-------------v-----------+     +--------------v----------------+
| Storage (flash)         |     | Platform                      |
|  LKS2 快照：PIN/凭据/   |     |  fill_random()                |
|  UV 模式/配置           |     |  set_prompt(&Prompt)          |
|                         |     |  poll_user() -> UserEvent     |
+-------------------------+     +--------------+----------------+
                                               |
                     +-------------------------+-------------------------+
                     v                                                   v
        +--------------------------+                    +--------------------------+
        | UiModel (core 内纯逻辑)  |                    | 板级驱动 (chip crate)    |
        | Prompt -> UiView 映射：  |                    |  按键/矩阵键盘/触摸      |
        |  "注册到 example.com?"   |                    |  OLED 显示 / LED / 蜂鸣器 |
        |  "输入 PIN (剩 7 次)"    |                    |  驱动零散输入为语义事件  |
        +--------------------------+                    +--------------------------+
```

要点：

* **CtapHidLink 每传输一份**：CTAPHID 的 CID 是传输内作用域，接收重组/发送缓冲/keepalive 也应按传输隔离，否则 USB 的响应可能被推到 BLE 通道。链接层只依赖 `LinkSink`（把完整 CTAPHID 消息交给 Router；从 Router 取 64 字节响应包）。
* **Platform 升级为"提示 + 事件"模型**：core 告诉平台"现在在等什么"（`set_prompt`），平台把物理输入翻译成语义事件（`poll_user`），并把按键/键盘/屏幕/LED 的组合留在板级 crate。这样 host 测试可以用脚本化输入验证所有状态机，不需要模拟引脚。
* **Prompt 是纯数据**（`&str` 借用 + 枚举），core 不接触显示驱动；`UiModel` 负责把 Prompt 映射为显示行/LED 模式，板级只负责渲染和采集。

---

## 3. 输入确认（UP / UV 确认）

### 3.1 接口草案

```rust
// librekey-core::platform

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TransportId { Usb, Ble, Other(u8) }

/// 等待用户操作时下发给平台的全部上下文。
#[derive(Clone, Copy)]
pub enum Prompt<'a> {
    None,
    /// 需要物理确认（touch / button）。operation 决定屏幕与 LED 文案。
    Touch {
        operation: Operation,       // MakeCredential / GetAssertion / Reset / ClientPin？
        rp_id: Option<&'a str>,     // 防钓鱼：必须显示/无法显示时用声光区分
        user_name: Option<&'a str>,
        transport: TransportId,
    },
    /// 需要内置 PIN 输入（内置 UV 模式）。
    Pin {
        purpose: PinPurpose,        // SetFirst / Verify / Change / UnlockAfterBlock?（见 §4）
        retries_left: u8,
        min_len: u8,
        max_len: u8,
        transport: TransportId,
    },
}

#[derive(Clone, Copy)]
pub enum UserEvent {
    None,
    Confirm,                 // 按下/触摸（边沿触发）
    Deny,                    // 显式拒绝（取消键 / 长按 / 屏幕选 "拒绝"）
    Cancel,                  // 中止当前操作（等同 CTAPHID CANCEL 语义）
    Pin(PinInput),           // 内置 PIN 收集完成或取消
}

#[derive(Clone, Copy)]
pub enum PinInput {
    Cancel,
    Entered(PinBuffer),      // 4..=63 字节，Drop 时清零
}

pub trait Platform {
    fn fill_random(&mut self, out: &mut [u8]);
    /// core 在进入/更新/结束等待状态时调用。
    fn set_prompt(&mut self, prompt: Prompt<'_>);
    /// 非阻塞轮询；由 Authenticator::tick() 驱动（5 ms 一次）。
    fn poll_user(&mut self) -> UserEvent;
}
```

现有 `Platform::user_presence(&mut self) -> Presence` 被 `set_prompt` + `poll_user` 取代；host 的 `HostPlatform` 改为脚本化事件队列，`auto_present` 等价于"每个 Touch prompt 自动返回 Confirm"。

### 3.2 语义规则

| 规则 | 说明 |
| --- | --- |
| 边沿触发 | 一次按下只确认一次；必须松开后才能确认下一次（沿用当前 `last_pressed` 逻辑） |
| 显式拒绝 | 有屏幕时第二按键/屏幕菜单返回 `Deny` → 当前命令返回 `CTAP2_ERR_OPERATION_DENIED`；单按键板长按 ≥ 1.5 s 同样作为 Deny（由板级把长按翻译为 `Deny`） |
| 取消 | 板级取消键或主机 `CTAPHID_CANCEL` 都走取消路径；返回 `CTAP2_ERR_KEEPALIVE_CANCEL` |
| 超时 | 30 s 无操作 `CTAP2_ERR_USER_ACTION_TIMEOUT`；期间每 100 ms 由 core 发 `KEEPALIVE(UP_NEEDED)`（已有） |
| 上下文可见 | 有屏幕时显示"操作 + RP ID + 用户名 + 传输图标"；无屏幕时 LED 区分传输（USB 慢闪 / BLE 快闪双色） |
| 不泄漏 | Prompt 中的 `rp_id` 只用于显示；不写入持久化存储 |
| 并发 | 同一时刻只有一个 pending（见 §6），新命令得到 busy/取消而不是共享确认 |
| 拒绝抖动 | 连续 3 次 `Deny` 后对同一传输的后续确认强制 1 s 冷却（防误触/防恶意连续弹窗），计数仅保存在 RAM |

### 3.3 时序（以 makeCredential 为例）

```
Host/Transport      CtapHidLink       Engine                    Platform(UI)       User
  |  CBOR makeCred  -->|              |                          |                 |
  |                    |--msg+origin->|                          |                 |
  |                    |              |--set_prompt(Touch{rp})-->|  显示 "注册到     |
  |                    |              |  Pending(MakeCred)       |   example.com?"  |
  |                    |              |<-keepalive--- 100ms ---->|  LED 慢闪        |
  |<--KEEPALIVE(packet)|---tx---------|                          |                 |
  |                    |              |<---poll_user: Confirm----|  按下触摸/按键   |
  |                    |              |  生成凭据/落盘/签名       |                 |
  |                    |<--CBOR resp--|--set_prompt(None)------->|  显示完成/LED 灭 |
  |<--CBOR resp packets|              |                          |                 |
```

`Pending` 结构（`MakeCredential` / `GetAssertion` / `Reset`）新增 `transport: TransportId`、`prompt_sent: bool`；`tick()` 里统一做：`set_prompt`（仅在进入/变化时）→ `poll_user()` → 状态机迁移 → keepalive/timeout。屏幕渲染由 `UiModel` 从 `Prompt` 生成 `UiView { line1, line2, led, beep }`（定长 `heapless` 风格结构，core 不对其内容做逻辑判断），板级驱动只负责画。

### 3.4 板级输入抽象（chip crate）

```
InputSource  (按键 >=2 个 / 4x4 矩阵键盘 / 触摸) -> 原始事件 { Press(k), Release(k) }
        |  去抖 20 ms、长按判定、组合键
        v
UiInput: 轮询后产生 UserEvent::Confirm / Deny / Key(c) / Backspace / Enter
        v
Prompt 为 Pin 时把 Key 路由到 PinPad 收集器；为 Touch 时 Key(Confirm 键) 才映射 Confirm
```

有屏幕时 `Confirm` 由"确认"键产生；无屏幕时主按键按下即 `Confirm`，长按即 `Deny`。输入驱动、屏幕驱动放 `chips/<chip>/ui/` 或独立 `librekey-ui` crate（由多个芯片复用同一套 `UiModel`）。

---

## 4. PIN 输入

### 4.1 两种 UV 形态，共享同一份 PIN 状态

| 形态 | 入口 | `getInfo.options` | CTAP2 请求中的表现 |
| --- | --- | --- | --- |
| A. clientPIN（现有实现） | 主机弹窗，`authenticatorClientPIN` 协议 1/2 加密传输 | `clientPin = true`（已设置时） | 请求带 `pinUvAuthParam` + `pinUvAuthProtocol`，或带 `uv: true` 但由主机的 clientPIN 授权流程处理 |
| B. 内置 PIN（本次新增） | 设备键盘/触摸 + 屏幕（或 4 键 + LED 提示） | `uv = true`、`clientPin = false`、（`up = true`） | 请求带 `uv: true`，由设备本地完成 PIN 验证后置 UV 标志；不需要 `pinUvAuthParam` |
| C. 指纹/生物识别（将来） | 指纹模块 | `uv = true` | 同 B，本地完成匹配 |

**模式互斥但存储统一**：一台设备的 PIN 只有一份（`pin_set`、`pin_hash`、`pin_retries`），由两种入口共用；用哪种入口由板级配置决定并在 `getInfo` 中如实反映（`uv` / `clientPin`）。不允许同时宣称 `uv=true` 与 `clientPin=true` 之外的双入口并发授权，避免安全语义混乱；设计上：

* `uv=true` 的请求：如果平台配置为内置 PIN，走本地 PIN 提示并置 UV=1；如果配置为无内置 UV，则 `uv=true` 仍必须由 `pinUvAuthParam` 提供（当前行为）。
* 在内置 PIN 模式下收到 `authenticatorClientPIN` → 返回 `CTAP2_ERR_UNSUPPORTED_OPTION`（`clientPin` 选项为 false）。
* PIN 策略集中在一处（`librekey-core::pin`）：长度 4..=63 字节（Unicode 规范化由主机/键盘 ROM 保证 ASCII 数字/字符），8 次重试，第 8 次失败后 `pin_retries = 0` 且返回 `CTAP2_ERR_PIN_BLOCKED`，直到 `reset`。

### 4.2 内置 PIN 流程

1. **首次设置**：内置 PIN 模式没有主机侧的 `clientPIN` 通道（`clientPin=false`），PIN 只能由设备本地输入。本设计规定：当主机发来一个带 `uv: true` 的命令而 `pin_set == false` 时，引擎下发 `Prompt::Pin { purpose: SetFirst }`，设备本地要求输入两遍 PIN（输入 + 确认）；两次一致且满足长度策略后写入 PIN 哈希并继续原来的 makeCredential/getAssertion 请求；不一致则提示重输（不消耗重试次数），取消则本次命令返回 `CTAP2_ERR_KEEPALIVE_CANCEL`。`reset` 清除 PIN，下一次带 `uv` 的请求会重新触发 `SetFirst`。
2. **验证**：`Prompt::Pin { purpose: Verify, retries_left }`；用户输入完成 → core 用与 clientPIN 相同的 PIN 哈希校验路径校验（共享同一份重试计数）→ 成功则本次响应置 UV=1；失败则 `pin_retries -= 1` 并持久化，本次命令结束并返回 `CTAP2_ERR_PIN_INVALID`（与 clientPIN 行为一致），主机重新发起请求时本地 UI 显示"PIN 错误，剩 N 次"后再允许输入。
3. **修改**：设备本地设置入口（长按组合键进入菜单）→ `Prompt::Pin { purpose: Change }`：先验证旧 PIN（占用重试计数），再输入两遍新 PIN。
4. **取消/超时**：PIN 提示可被取消键或 30 s 超时中止，返回 `CTAP2_ERR_KEEPALIVE_CANCEL` / `CTAP2_ERR_USER_ACTION_TIMEOUT`，不计失败次数。
5. **阻塞态**：`pin_retries == 0` 时，需要 UV 的命令直接返回 `CTAP2_ERR_PIN_BLOCKED`，不再弹出 PIN 提示。

### 4.3 状态存储变更（LKS1 → LKS2）

`state.rs` 快照 `magic` 升级为 `"LKS2"`（旧状态视为 fresh 并擦除，符合"开发阶段不做后向兼容"）：

```
新增字段：
  uv_mode u8                 // 0 = 仅 clientPIN（默认，兼容当前行为）
                             // 1 = 内置 PIN（uv=true, clientPin=false）
  flags/配置位 u8            // 保留：是否允许 ble、是否启用 WYSIWYS 等
  （可选，未来）hmac-secret 凭据扩展计数等
```

为什么不改 PIN 存储结构：两种模式的 PIN 校验、重试、阻塞语义完全一致，差异只在"PIN 由谁采集、如何授权"。写入磨损：失败重试计数写入会触发整份快照提交（~1.5 KB 级），8 次失败才阻塞，远低于 Flash 擦写寿命，不需要单独 kv 页。

### 4.4 PIN 输入安全要求

* `PinBuffer([u8; 63] + len)` 实现 `Drop` 时 `volatile` 清零；core 计算完 PIN 哈希后立刻清零副本；禁止在日志/defmt/panic 中打印。
* 屏幕掩码显示（`****` 或固定数量圆点），不回显字符；只允许 ASCII 可打印字符的键盘映射或数字键盘（4–12 位数字 PIN 亦可，长度策略按配置，4..=63 字节上限）。
* 显示顺序：先显示 `Prompt` 的用途与传输图标，再显示输入框；错误/重试/阻塞文案由 `UiModel` 统一生成，保证与协议状态一致。
* 本地菜单（设置/修改 PIN/BLE 配对）入口需要组合键或长按，防止误触发；进入后 30 s 无操作退出。

---

## 5. BLE 架构设计

### 5.1 设计原则：一套 BLE 传输，两种可插拔后端

BLE 设计为**后端可替换**：CTAPHID 分帧、Router 接入、访问控制与配对交互策略全部共用，只有"谁提供 GATT 字节流与链路事件"不同。接缝是一个 trait：

```rust
// librekey-ble（无硬件依赖，host 可测公共层）

pub trait BleBackend {
    /// 把 64 字节 CTAPHID 包发给主机（内部按 ATT MTU 做 GATT 通知分片）。
    fn send_report(&mut self, report: &[u8; 64]) -> Result<(), BleError>;
    /// 非阻塞取出一个已重组好的 64 字节 CTAPHID 包。
    fn poll_report(&mut self, now_ms: u64, out: &mut [u8; 64]) -> bool;
    /// 配对 / 广播 / 连接控制事件。
    fn poll_control(&mut self) -> BleControl;
    fn set_discoverable(&mut self, on: bool);
    fn pairing_io(&mut self, io: PairingIo); // DisplayYesNo / KeyboardOnly / Reject
    /// Passkey Entry only: the 6-digit code the user typed locally
    /// (default implementation is a no-op for backends that do not need it).
    fn pairing_passkey(&mut self, _passkey: u32) {}
}

pub enum BleControl {
    None,
    Advertising(bool),                   // 发现窗口开关
    Connected { bonded: bool, encrypted: bool },
    Disconnected,
    PairingPasskeyInput { retries: u8 }, // 无屏幕：主机显示 6 位，本地键盘输入
    PairingNumericCompare { code: u32 }, // 有屏幕：显示 + 确认/拒绝
    PairingFailed(u8),
    PairingComplete { slot: u8 },
}
```

后端按芯片能力二选一（由 chip crate / Cargo feature 决定，Router 以上代码不变）：

| 后端 | 适用 | 谁做什么 |
| --- | --- | --- |
| **伴生后端** `ble-companion` | MCU 没有 BLE 射频（CH32V203 等） | 主控跑 CTAP2 + UI；BLE 伴生 MCU（CH582/CH592 等）跑 BLE 协议栈、FIDO BLE GATT 服务、配对/绑定/广播，通过 UART/SPI 与主控交互（§5.2） |
| **内置后端** `ble-native` | MCU 自带 BLE 射频（**ESP32-C3 首选**，已验证编译；后续 CH32V208、ESP32-C2/C6 等） | 同一颗 MCU 上同时跑 `librekey-core`、UI 与 BLE 协议栈；chip crate 的 `NativeBle` 直接实现 `BleBackend`（§5.3） |

两种后端共用 `librekey-ble` 公共层（纯逻辑、host 可单测）：

* `BleReportAssembler` / `BleReportSplitter`：64 字节 CTAPHID 包 ↔ 任意长度 GATT 写/通知字节块（按 ATT MTU 23/67/247 重组与分片），带长度、序号与超时校验。
* `BleSecurityPolicy`：发现窗口（按键开启 60 s，超时自动关闭）、只接受已绑定且已加密的连接、按设备能力选择配对方式（有屏幕 → Numeric Comparison；无屏幕/键盘 → Passkey Entry）、配对 6 位码复用 §4 键盘子系统（不经过 CTAP PIN 状态、不占 PIN 重试次数）、连续配对失败限速、`reset` 时清空绑定。
* 控制事件到 `Prompt` / LED 的映射（发现窗口指示灯、配对确认提示）。

### 5.2 伴生后端（主控无 BLE）

硬件：`CH32V203 --UART(USART)/SPI--> BLE 伴生 MCU`（伴生固件 = BLE 协议栈 + FIDO BLE GATT 服务 + 绑定存储 + 本帧协议）。

主控 ↔ 伴生 MCU 帧协议（定义在 `librekey-ble`，host 用模拟两端测试）：

```
[SOF 0xA5 0x5A][type u8][len u16][seq u16][payload ≤ 64][crc16]
type: DATA(主→伴 CTAPHID 64B) / DATA(伴→主 CTAPHID 64B)
      ACK / NAK / HEARTBEAT / DISCOVERABLE(on/off) / PAIRING_IO / PAIRING_EVENT / SECURITY_STATE
      UNBIND_ALL / UNBIND(slot)
```

* 帧载荷是完整 64 字节 CTAPHID 包（伴生 MCU 已完成 ATT 分片重组），主控不解析 GATT。
* ACK + seq + 重传 3 次 + 1 s 心跳；UART 断链视为 BLE 断开（`BleControl::Disconnected`），重连后 CTAPHID 需重新 INIT。
* 伴生 MCU 在未完成配对 / 未加密 / 未绑定时不向主控转发任何 DATA 帧（安全策略下沉一层，主控 `BleSecurityPolicy` 再校验一次）。
* 配对交互：伴生 MCU 上报 `PAIRING_EVENT`（Passkey Entry 需输入码 / Numeric Comparison 显示码）→ 主控 UI 提示 → 用户输入/确认 → `PAIRING_IO` 回应。
* 绑定信息（LTK/IRK/对端地址，最多 8 个）存伴生 MCU 自身 Flash；主控 `reset` 时发 `UNBIND_ALL` 连带清除（FIDO reset 同时清除用户凭据与配对关系）。
* 透明串口模块（AT/透传）不提供标准 FIDO BLE GATT 服务与可控配对，只可作早期 CTAPHID 帧通路原型，不作为正式后端。

### 5.3 内置后端（MCU 自带 BLE）

**首选落地：ESP32-C3**（`chips/esp32` + `firmware/esp32`，原名 `chips/esp32c3` + `firmware/esp32c3`，详见 [`esp32.md`](esp32.md)），ESP32-C 家族共用同一套代码（仅 chip feature/引脚不同）；CH32V208 等后续按同样接缝移植。

* **协议栈组合**：`esp-hal` 1.3 + `esp-radio` 的 BLE 控制器（`BleConnector`，ROM blob）+ `esp-rtos` + `embassy-executor` + `trouble-host` 0.8（纯 Rust host：GATT server、L2CAP、SMP/LE Secure Connections、绑定）。`trouble-host` 启用 `security` 与 `default-packet-pool-mtu-255`。
* **chip crate 实现 `NativeBle: BleBackend`**：静态 `embassy-sync` 通道（`RX_REPORTS`/`TX_REPORTS`/`CONTROLS`，各 64 字节报告）连接同步的固件主循环与异步 BLE 任务；`Signal` 传递 `set_discoverable`/`pairing_io`/`pairing_passkey`/`unbind_all`。GATT 服务（`0xFFFD`）与 SMP 事件处理都在 chip crate 的 `ble` 模块，固件只写板级胶水（按钮、控制台、`BleSecurityPolicy` 驱动循环）。
* **GATT**：`fidoControlPoint`（写/无响应写，authenticated，512 B）、`fidoStatus`（notify，authenticated）、`fidoControlPointLength`（读，512）、`fidoServiceRevisionBitfield`（读/写，`0x20`）。除 trouble 宏的 `permissions(authenticated)` 外，处理写入前再校验 `SecurityLevel::encrypted() && authenticated()`。
* **配对**：由 `BleBackend::pairing_io` 回答 IO 能力。无屏无键盘的最小板上 `KeyboardOnly` → Passkey Entry：主机显示 6 位码，固件通过 USB Serial/JTAG 控制台读取 6 位数字（30 s 超时/取消则 `Reject`），经 `pairing_passkey(code)` 交给栈的 `pass_key_input`；`DisplayYesNo` 板才允许 Numeric Comparison 确认（`pass_key_confirm`），能力不匹配时 `pass_key_cancel`，禁止 Just Works。
* **绑定存储的限制**：`trouble-host` 0.8 只有内存绑定表（无持久化 `BondStore` trait），重启后需重新配对，`reset`/`unbind_all` 通过 `remove_bond_information` 清空 RAM 表。持久化到独立 Flash 区为后续工作；ESP32-C3 的 `storage` 分区目前只存 `librekey-store` 凭据快照（与 CH32V203 相同的双 bank 格式，已抽为共享 crate `crates/librekey-store`）。
* **地址**：当前用硬件 RNG 生成的静态随机地址（每启动一次，最高两位置位），尚未实现 RPA/IRK 轮换（见 §5.5 与 `docs/esp32.md` 已知限制）。
* **传输现实**：ESP32-C3 只有固定功能 USB Serial/JTAG（CDC-ACM），无 USB-OTG/USB HID，因此 BLE 是唯一主机传输；控制台仅用于日志与配对码输入。CH32V208 若同时带 USB，则 USB + BLE 双传输天然满足 §6。

### 5.4 协议与分帧（FIDO over BLE 帧，bridge 到内部 CTAPHID）

真实 FIDO2 over BLE 传输在 GATT 写入/通知上使用 **FIDO BLE 帧**，不是 64 字节 CTAPHID 报告：

```
Host (browser/OS) ── ATT Write/Notify ──> FIDO BLE GATT 服务（0xFFFD）
      │  首片：CMD(bit7=1)|HLEN|LLEN|data（CMD: PING 0x81 / KEEPALIVE 0x82 / MSG 0x83 / CANCEL 0xBE / ERROR 0xBF）
      │  续片：SEQ(0x00..0x7F)|data；每片长度 ≤ min(ATT_MTU-3, controlPointLength)
      v
FidoFrameAssembler → CtapBleBridge ──(内部 64B CTAPHID 报告)──> Router(TransportId::Ble) ──> CTAP2 Engine
      ▲                                      │
      └── FidoFrameSplitter ←────────── Router 出站报告（KEEPALIVE 0x3B / ERROR 0x3F / CBOR 0x10）
```

* 公共层 `librekey-ble::fido`（`no_std`、host 单测）提供 `FidoFrameAssembler` / `FidoFrameSplitter` 与 `CtapBleBridge`。两种 BLE 后端（伴生/内置）共用这套帧层，CH32V203 的伴生链路（§5.2）则把 GATT 层放到伴生 MCU，主控侧继续传 64 字节 CTAPHID 报告。
* `CtapBleBridge` 不改 `librekey-core`：每次连接 `link_up()` 先向 `Router` 发一次合成 CTAPHID `INIT` 取回 CID；之后主机 `MSG` ↔ CTAPHID `CBOR(0x10)`、`CANCEL` ↔ CTAPHID `CANCEL(0x11)`、`KEEPALIVE` 状态映射（1=处理中，2=需要触摸）、`ERROR` 映射（`0x3F`→`0xBF`，CTAPHID `MSG_CANCELED 0x2D` 映射为载荷 `[0x2D]` 的 `MSG` 帧）；`PING` 由 bridge 本地回显。断连 `reset()` 清桥状态。
* **已修正**：`librekey-core` 的 CTAPHID 帧约定已与规范一致（初始包命令字节 bit7=1、续包 seq bit7=0、`INIT` 负载为 8 字节 nonce），`CtapBleBridge` 与 host 测试同步更新。
* `maxMsgSize` 仍为 1024；keepalive 100 ms；BLE 连接间隔/MTU 由主机协商，分片大小取 `min(ATT_MTU-3, 512)`。

### 5.5 BLE 安全与隐私策略（公共策略层，两个后端都强制执行）

| 项 | 设计 |
| --- | --- |
| 链路安全 | 必须 LE Secure Connections + 加密 + MITM；未加密连接上的 GATT 写入直接丢弃/断开 |
| 配对方式 | 有屏幕：Numeric Comparison（屏幕显示数字 + 确认键）；无屏幕：Passkey Entry（主机显示 6 位数字，设备键盘输入）；**禁止 Just Works** 用于 CTAP 通道 |
| 绑定 | 最多 8 个绑定；伴生后端存伴生 MCU，内置后端存主控独立 Flash 区；解绑由本地菜单长按确认；`reset` 一并清除 |
| 广播 | 默认不广播；按键或菜单开启 60 s 发现窗口，窗口结束自动停止；空闲 30 s 无连接回到不可发现；使用可解析私有地址（RPA） |
| 访问控制 | 仅已绑定且加密的主机允许 CTAPHID；新主机必须先在发现窗口完成配对 |
| 与 PIN 的关系 | BLE 绑定 ≠ 用户验证：BLE 上的 CTAP2 `uv` 语义与 USB 完全一致（内置 PIN 或 clientPIN）；配对码输入不经过 CTAP PIN 状态 |
| 日志/调试 | 不把 CTAP 载荷、PIN、配对码写入日志；发布固件关闭或加锁调试接口 |

### 5.6 电源与性能

* 伴生后端：BLE 射频功耗在伴生 MCU 上，主控在无 pending 时可进入 WFI；伴生 MCU 在广播关闭/无连接时进入低功耗，主控仍保持 USB 可用（双传输同时在线）。
* 内置后端：BLE 与 USB 同芯片，按芯片低功耗模式在无连接时降频/睡眠；注意 BLE 协议栈与 USB 中断共存时的时延。
* 连接间隔建议 7.5–30 ms；ATT 分片引入的额外延迟远小于 30 s 提示超时；`KEEPALIVE` 仍按 100 ms 由 core 发出。

## 6. 多传输路由与并发

### 6.1 设计原则

1. **每传输独立 Link**：`CtapHidLink` 拥有自己的 `channels[4]`、`rx` 重组缓冲、`tx` 队列、keepalive 计时；由 `Router` 驱动 `handle_packet(report, now)`（入站）和 `next_packet()`（出站）。链路层不感知 CTAP2。
2. **共享一个 Engine**：`Authenticator`（建议重命名/拆分为 `CtapEngine`）保留一份：状态、PIN、`pending`、`pin_token`、`key_agreement`、`last_assertion`。Engine 的 `Pending` 带 `origin: (TransportId, cid)`，完成时把 CTAPHID 响应投递回对应 Link。
3. **单 pending**：同一时刻整个设备只允许一个等待用户的操作（跨传输也一样）。当 pending 属于 (Usb, cid1) 时：
   * 同 Link 的 `CTAPHID_CANCEL`（匹配 cid1，或广播 CID `0xFFFFFFFF`）→ 取消该 pending，`CANCEL` 报文本身不应答；其余 CID 上的 `CANCEL` 忽略（2026-12-18 实现，已通过 host 测试验收，见 [`improvement-plan.md`](improvement-plan.md)）；
   * 其他传输/通道发来的 CTAP2 命令 → 返回 `CTAPHID_ERR_CHANNEL_BUSY`（或 CTAP2 层面的 busy，按规范选择），不打断当前提示；
   * `INIT` / `PING` / `WINK` 仍可在任意链路上响应（不触碰 pending）。
4. **提示显示来源**：`Prompt` 带 `transport` 字段；有屏幕时显示 `USB`/`BLE` 图标与"将确认来自 BLE 的请求"，防止在 USB 上发起操作、在 BLE 上被钓鱼确认。无屏幕时用不同 LED 节奏区分（USB 慢闪、BLE 快闪）。
5. **优先级**：USB 与 BLE 对等，不做静态优先级；先到先得，pending 期间后到者 busy。若将来加 NFC，同样处理。
6. **BLE Link 与后端解耦**：`CtapHidLink(Ble)` 的入站包来自 `BleBackend::poll_report()`，出站包走 `BleBackend::send_report()`；Router 与引擎不区分伴生后端和内置后端，切换后端不改上层代码。

### 6.2 Router 伪接口

```rust
pub enum LinkEvent {
    Message { transport: TransportId, cid: u32, cmd: u8, payload: VecLike },
    Error { .. },
}

pub struct Router<S, P> {
    engine: CtapEngine<S, P>,
    links: [Option<CtapHidLink>; 2], // Usb, Ble
    clock: ...
}

impl Router<_, _> {
    /// 任一传输收到 64 字节报告。
    pub fn on_report(&mut self, transport: TransportId, report: &[u8; 64], now_ms: u64);
    /// 任一传输需要下一包（US 主动取，BLE 由伴生 MCU 拉取/通知）。
    pub fn next_packet(&mut self, transport: TransportId, out: &mut [u8; 64]) -> bool;
    /// 5 ms tick：驱动所有 link 的超时/keepalive + engine.tick()。
    pub fn tick(&mut self, now_ms: u64);
}
```

### 6.3 内存预算（CH32V203RBT6，64 KiB SRAM）

| 项 | 估算 |
| --- | --- |
| 现有 bss（engine + USB embassy + stack 预留） | ~9 KiB |
| 第二个 CtapHidLink（rx 1 KiB + tx 768 B + 通道/状态 ~100 B） | ~1.9 KiB |
| `librekey-ble` 公共层 + 伴生链路帧缓冲（收发各 ~80 B；内置后端无此项） | < 0.3 KiB |
| UI：`UiModel` + `UiView`（2 行文本/字符缓冲）+ 屏幕帧缓冲（128×32 单色 = 512 B） | ~1 KiB |
| PIN 输入缓冲与状态（63 B × 2 + 状态） | < 0.2 KiB |
| **合计** | 约 12–13 KiB（余量充足；C8T6 仍是 Flash 受限而非 RAM 受限） |

### 6.4 `getInfo` 选项矩阵

| 配置 | `up` | `uv` | `clientPin` | `pinUvAuthProtocols` | 说明 |
| --- | --- | --- | --- | --- | --- |
| 仅客户机 PIN（默认，当前行为） | true | false | `pin_set` 布尔（已设置 PIN 时 true） | [2, 1] | 请求 `uv:true` 需 pinUvAuthParam；`getInfo` 另声明 `pinUvAuthToken: true`（2026-12-18 实现，已通过 host 测试验收，见 [`improvement-plan.md`](improvement-plan.md)） |
| 内置 PIN | true | true | 省略或 false | 省略或保持（对 host 无意义） | 请求 `uv:true` 触发设备端 PIN |
| 内置 PIN + 指纹（将来） | true | true | 省略 | 省略 | 指纹失败可回退 PIN（可配置） |

---

## 7. 板级参考设计（CH32V203RBT6 + BLE 伴生）

| 子系统 | 器件/接口 | 引脚建议（可按板调整） |
| --- | --- | --- |
| 主控 | CH32V203RBT6，96 MHz HSI，USB PA11/12 | — |
| 确认按键 | 主按键（触摸/轻触）+ 取消键 | PA0（主，沿用），PA2（取消） |
| 数字键盘（PIN/Passkey） | 3×4 矩阵键盘或 4 个复用键（上/下/确认/取消）+ 屏幕软键盘 | PC0–PC6 等 7 根 GPIO；或 I2C 键盘控制器 |
| 显示 | 0.49"/0.96" 单色 OLED，SSD1306 I2C | PB8/PB9（I2C1 重映射）或软件 I2C |
| 声光 | LED（沿用 PC13）+ 无源蜂鸣器 | PC13，PB5 |
| BLE 伴生 | CH582/CH592 或类似 BLE MCU，UART 与主控互联 | USART1 TX/RX + 1 根唤醒/流控 |
| 调试 | SDI 打印或 SWD，量产关闭 | — |

内置 BLE 方案：若主控换成 CH32V208 等自带 BLE 的芯片，去掉伴生 MCU 与 UART 互联，其余（芯片、按键、OLED、声光）不变，BLE 后端切换为 `ble-native`。

无屏幕低配版：4–6 个按键 + 双色 LED + 蜂鸣器，通过"按键组合 + 声光序列"完成 PIN/Passkey 输入提示（错误码用闪烁次数表示），`UiModel` 同一套逻辑只换 `UiView` 渲染器。

---

## 8. 测试策略

| 层 | 方法 |
| --- | --- |
| UI 状态机 / Prompt 生成 | host 测试：脚本化 `FakePlatform`（预设 `UserEvent` 序列），验证 Confirm/Deny/Cancel/Timeout、keepalive 时序、连续拒绝冷却、Prompt 内容（RP ID、重试次数、transport 字段） |
| 内置 PIN | 脚本化 PIN 输入：首次设置两次一致/不一致、验证成功置 UV=1、错误扣减 retries 并返回 `PIN_INVALID`、第 8 次 `PIN_BLOCKED`、reset 后恢复、clientPIN 在内置模式返回 `UNSUPPORTED_OPTION`、`pinUvAuthParam` 仍被拒绝（uv 必须本地完成） |
| PIN 缓冲安全 | 单测：Drop 清零（调试构建可检查）、超长/不足长度拒绝、取消不计重试 |
| 分帧与多传输 | `BleReportAssembler` 单测：MTU 23/67/247 任意分片；乱序/截断/超长；`Router` 测试：USB 与 BLE 同时 CBOR、pending 归属、跨传输 CANCEL、busy、响应只回原传输 |
| BLE 公共层（`librekey-ble`） | host 测试：`BleReportAssembler`/`Splitter`（MTU 23/67/247 任意分片）、伴生帧协议（丢帧/重传/心跳/非法帧）、`BleSecurityPolicy`（发现窗口、未绑定/未加密拒绝、配对码超时、次数限速、reset 清绑定） |
| FIDO over BLE 帧与 bridge（`librekey-ble::fido`） | host 测试：FIDO 帧分片/重组/错误序列/超长；`CtapBleBridge` 9 项单元测试；`librekey-host/tests/ble_frames.rs` 6 项端到端（PING 本地回显、MSG `getInfo` 往返、大帧/大 PING、未知命令、空 MSG、重连合成 INIT） |
| BLE 后端 | 伴生后端：伴生 MCU 固件 + 模拟主机 HIL；内置后端：同一套用例跑在 `NativeBle` 上。覆盖配对（Numeric Comparison/Passkey Entry）、未加密写入被拒、非绑定主机被拒、广播窗口超时、断连重连后 CTAPHID 恢复、reset 后绑定失效 |
| 屏幕/键盘驱动 | 板级单元测试仅覆盖按键去抖/矩阵扫描映射；外观与交互由用户手动验收 |
| 尺寸预算 | CI 检查固件 ELF 大小（当前 93 KiB，112 KiB 上限，新增 UI+BLE link 预计 +4–8 KiB，仍有余量） |

---

## 9. 分阶段落地计划

> 实施进度、测试数量、固件体积与下一步见 [`development-progress.md`](development-progress.md)。

| 阶段 | 内容 | 产出/验收 |
| --- | --- | --- |
| P1：UI 接口重构 | `Platform` 改为 `set_prompt` + `poll_user`；`Prompt`/`UserEvent` 模型；`UiModel` 纯逻辑；`Pending` 增加 transport/prompt 状态；host `FakePlatform` 重写现有 11 项测试 | host 测试全绿（现有协议行为不变）；固件使用单按键映射 Confirm、LED 映射 LED 模式 |
| P2：内置 PIN | LKS2 状态快照（`uv_mode`）；内置 PIN 首次设置/验证/修改/阻塞；`getInfo` 选项矩阵；单次错误返回 `PIN_INVALID`；键盘/屏幕驱动（`librekey-ui` 或 `chips/ch32v203/ui`）；host 测试覆盖 | host 测试新增 PIN 流程全过；固件在带 OLED+键盘的参考板上可用；用户手动验收 UI |
| P3：传输拆分与 Router | 把 CTAPHID 链接层从 `Authenticator` 拆出（`CtapHidLink` + `CtapEngine` + `Router`）；单 USB 链路回归通过 | 现有 host 测试 + 新增多传输仿真测试全绿；固件行为无回归 |
| P4a：BLE 公共层 + 伴生后端 | `librekey-ble`：`BleBackend` trait、`BleReportAssembler`/`Splitter`、`BleSecurityPolicy`、伴生帧协议（host 模拟两端测试）；伴生 MCU 固件（FIDO BLE GATT 服务 + LE Secure Connections + 绑定/广播）；CH32V203 通过 UART 接入伴生后端 + Router | 公共层 host 测试全绿；BLE HIL 通过；浏览器/系统 WebAuthn 可经 BLE 完成注册与登录；记录硬件与配对流程（`docs/ble.md`） |
| P4b：BLE 内置后端 | **ESP32-C3 先行**（`chips/esp32` + `firmware/esp32`，esp-radio BLE + trouble-host）：`NativeBle`、FIDO GATT 服务、SMP 配对（KeyboardOnly Passkey Entry 经串口输码）、`CtapBleBridge` 复用 Router，core 零改动；后续扩展到 ESP32-C2/C6 与 CH32V208，并补绑定持久化 / RPA | ESP32-C3 固件编译链接通过、host 测试全绿、串口/按键/配对流程可用；真实硬件 HIL 与 WebAuthn 流程由用户验收（详见 `docs/esp32.md`）；绑定持久化与 RPA 为已知限制 |
| P5：高级 UI | WYSIWYS（显示完整的 RP ID、用户名、操作），本地设置菜单（修改 PIN、解绑 BLE、恢复出厂），指纹接口预留 | 用户手动验收；威胁模型文档更新 |

### 待决问题

1. FIDO BLE GATT 的具体 UUID/特征语义在实现时需对照 FIDO 官方 CTAP2 BLE 传输绑定规范逐字段核对（本文只约定分层与分帧边界）。
2. 伴生 MCU 选型（CH582/CH592 或其他）以及两芯片链路的物理层优先 UART 还是 SPI；伴生固件的维护形态（独立仓库/子目录）。
3. 参考板是否标配 OLED（决定 Numeric Comparison、WYSIWYS 能否启用，以及 Passkey Entry 的键盘形态）。
4. 内置 PIN 首次设置的触发方式（当前设计为首次 `uv` 请求触发 `SetFirst` 提示），需与目标浏览器行为确认兼容。
5. ~~内置 BLE 主控选型~~ —— 已定 **ESP32-C3 先行**（Rust 生态 `esp-hal` + `esp-radio` + `trouble-host`，无需 C SDK FFI）；CH32V208 后置。剩余待决：trouble-host 绑定持久化方案、RPA/IRK 支持，以及 `librekey-core` CTAPHID 位约定是否修正。
