# Passkey 物理形态概念图（SVG 矢量稿）

本目录是 LibreKey passkey 的**硬件形态概念示意**，全部为手写几何的纯矢量 SVG
（无位图、无外链字体；文字使用系统字体栈），由仓库脚本
[`scripts/gen_passkey_styles.py`](../../../scripts/gen_passkey_styles.py) 生成。

| 文件 | 形态 | 说明 |
| --- | --- | --- |
| `overview.{svg,png}` | 总览 | 五种形态并排对照（1600×948） |
| `01-usb-a-translucent.{svg,png}` | 透明 USB-A 钥匙 | 透明 PC 壳露出 PCB，USB-A 直插，挂孔 + 确认键 + LED |
| `02-usb-c-metal.{svg,png}` | 金属 USB-C 钥匙 | 阳极氧化铝一体机身，超薄无盖，触控确认环 + 挂孔 |
| `03-nfc-card.{svg,png}` | NFC 感应卡 | 卡片形态（85.6×54 mm），贴靠手机或读卡器免插拔 |
| `04-keypad-oled-terminal.{svg,png}` | 键盘屏终端 | 4×3 物理键盘 + 128×64 OLED，对应 CH32V203 参考板的板载 PIN UI |
| `05-round-keyfob.{svg,png}` | 钥匙扣圆币 | 无接口圆币挂件，BLE + NFC 双通道，单键 + 环灯 |
| `01-usb-a-translucent-views.{svg,png}` | 01 三视图 | 正视图 + 侧视图（宽/长/厚尺寸标注）+ 3 层爆炸图 |
| `02-usb-c-metal-views.{svg,png}` | 02 三视图 | 正视图 + 侧视图 + 4 层爆炸图（前壳/触控键/PCB/后壳） |
| `03-nfc-card-views.{svg,png}` | 03 三视图 | 正视图 + 侧视薄边 + 3 层爆炸图（面层/NFC 天线 inlay/基材） |
| `04-keypad-oled-terminal-views.{svg,png}` | 04 三视图 | 正视图 + 侧视图 + 4 层爆炸图（前壳/按键/PCB/后壳） |
| `05-round-keyfob-views.{svg,png}` | 05 三视图 | 正视图 + 侧视图 + 3 层爆炸图（金属环/圆形 PCB/背盖） |

说明：

* 图中**尺寸均为参考值**，只用于表达形态比例，不是结构/外壳定稿。
* 海报单页 640×892；`*-views` 工程示意页 760×1056（A 区：正视图 + 侧视图 +
  尺寸标注；B 区：沿厚度方向分层的爆炸图）。侧视图/爆炸图的厚度方向为**示意放大**，
  尺寸标注仅为参考值。
* PNG 为 headless Chrome 以 2× 像素密度栅格化的预览（`overview.png` 3200×1896，
  单页 1280×1784，工程页 1520×2112）。
* 配色沿用仓库像素主题的强调色系（深石墨机身 + 青绿 `#2DD4BF` 强调 + 琥珀 LED）。

## 重新生成

```sh
python3 scripts/gen_passkey_styles.py           # 输出 SVG + PNG 预览
python3 scripts/gen_passkey_styles.py --no-png  # 只输出 SVG
```

PNG 依赖本机 headless Chrome/Chromium（`$CHROME` → macOS Chrome → PATH 中的
`google-chrome`/`chromium`/`msedge`）；找不到时自动跳过，仅输出 SVG。