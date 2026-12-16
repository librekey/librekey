# 原理图 / 架构图（KDL 文本定义）

本目录的图全部由 **KDL v2** 文本定义 + 仓库内的渲染器 `crates/librekey-schematic`
生成，改动直接编辑 `.kdl` 源文件后重新渲染即可，不再依赖 Python 脚本。

| KDL 源文件 | 输出（SVG / PNG） | 内容 |
| --- | --- | --- |
| `ch32v203-ref-schematic.kdl` | `ch32v203-ref-schematic.{svg,png}` | CH32V203 参考板逻辑连接图（电源、USB、按键、LED、OLED、矩阵键盘、Flash 分区） |
| `esp32c3-devkit-schematic.kdl` | `esp32c3-devkit-schematic.{svg,png}` | ESP32-C3 devkit 逻辑连接图（USB Serial/JTAG、BOOT、天线/BLE、安全策略、分区表） |
| `architecture-overview.kdl` | `architecture-overview.{svg,png}` | 软件 + 板级抽象总览（主机 → 传输 → Router → Authenticator → 端口 → 板级 → 具体实现） |

> 板级图是**逻辑连接图**：按固件实际使用的 GPIO/外设映射绘制，不包含物理封装引脚号、
> 去耦细节和调试口；精确接线与约束见 [`../ch32v203.md`](../ch32v203.md) 与
> [`../esp32c3.md`](../esp32c3.md)。

## 渲染

```sh
just schematics                       # 等价于下面这条命令
cargo run -q -p librekey-schematic -- render docs/schematics/*.kdl --out-dir docs/schematics
```

* 每个 `<name>.kdl` 产出 `<name>.svg` 与 `<name>.png`（`--no-png` 可只出 SVG）。
* PNG 由本机 headless Chrome/Chromium 把 SVG 栅格化为与画布同尺寸的图片：
  优先使用 `$CHROME`，其次 `/Applications/Google Chrome.app/...`，再其次从 `PATH`
  查找 `google-chrome`/`chromium`/`msedge`。找不到时只输出 SVG 并给出提示。
* `librekey-schematic check <file.kdl>...` 只做解析/渲染校验，不写文件。
* 渲染器仅依赖官方 `kdl` crate（KDL v2，`default-features = false`）+ `std`。

## KDL 格式速查

根节点是 `schematic width=… height=… [bg="…"]`，属性字符串必须加引号（KDL v2），
布尔值写作 `#true` / `#false`（目前只有 `mono=#true` / `italic=#true`）。

页面级节点（顺序无关）：`title "…"`、`subtitle "…"`、`badge "…"`、`footer "…"`。

| 节点 | 关键属性 | 说明 |
| --- | --- | --- |
| `panel` | `x y w h title stroke fill sw radius title-size` | 圆角面板 + 标题（`y+30` 基线，字号默认 15.5） |
| `rect` | `x y w h fill stroke sw radius dash` | 矩形/圆角矩形 |
| `text` | `x y "内容" size fill anchor weight mono italic` | 文本；`anchor=start/middle/end`，`weight=700/800` 或 `bold/heavy` |
| `rows` + 子 `row "…"` | `x y size lh fill weight` | 多行文本，`rows` 内按顺序每行递增 `lh` |
| `pill` | `x y "标签" color align size` | 网络标签胶囊；`x` 对应左/中/右边缘（`align=left/center/right`） |
| `line` | `x1 y1 x2 y2 stroke sw dash` | 直线 |
| `polyline` | `points="x,y x,y …" stroke sw dash` | 折线（走线） |
| `circle` / `dot` | `x y r fill stroke sw` | 圆（空心/实心点） |
| `arrow` | `x1 y1 x2 y2 color` | 带箭头的连线（自动生成 marker） |
| `ground` | `x y color` | GND 符号（接地端点在 `x,y`） |
| `button` | `x y color` | 常开按键符号：两端子在 `(x,y)` 与 `(x+46,y)`，桥臂在上方 |
| `resistor` | `x y w h color` | 水平电阻（默认 `w=62 h=20`） |
| `led` | `x y` | LED 符号（阳极 `x`、阴极 `x+20`，中心线 `y`） |
| `pin` | `id side=left/right x y stub name note note-color name-size note-size` | 器件引脚：`x,y` 是**外端点**，向内画 `stub` 长度，自动写引脚名/注释；并注册到连线表 |
| `anchor` | `id x y` | 只注册连接点、不绘制（接插件引脚、开关端子、走线拐点等） |
| `wire` | `"from" "to" via="x,y x,y" stroke sw dash` | 从 `from` 引脚/锚点到 `to` 引脚/锚点的折线，`via` 为中间拐点 |
| `group` | — | 仅用于分组组织，子节点按顺序渲染 |

颜色既可用调色板名（`ink`、`muted`、`faint`、`blue`、`sky`、`teal`、`green`、
`amber`、`red`、`purple`、`white/bg/panel`、`slate-100…500`、`blue-50/100/900`、
`indigo-50/100/600/800/900`、`violet-50/600`、`amber-50/100/900`、`teal-50/100/900/950`、
`none`），也可直接写 `#rrggbb`。

示例（最小原理图）：

```kdl
schematic width=480 height=320 {
    title "Demo"
    pin id="pa0" side="left" x=200 y=180 name="PA0" note="Confirm"
    anchor id="key" x=120 y=180
    button x=70 y=180
    wire "key" "pa0"
}
```

## 测试

`crates/librekey-schematic` 的单测覆盖官方 `kdl` 解析适配、SVG 渲染、pin/wire 解析与
错误处理；集成测试 `tests/repo_schematics.rs` 会渲染本目录全部 `.kdl`，防止源文件损坏。
（`just test` 会一并运行。）
