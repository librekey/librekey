# 原理图 / 架构图（KDL 文本定义）

本目录的图全部由 **KDL v2** 文本定义 + 仓库内的渲染器 `crates/librekey-schematic`
生成，改动直接编辑 `.kdl` 源文件后重新渲染即可，不再依赖 Python 脚本。

| KDL 源文件 | 输出（SVG / PNG） | 内容 |
| --- | --- | --- |
| `ch32v203-ref-schematic.kdl` | `ch32v203-ref-schematic.{svg,png}` | CH32V203 参考板逻辑连接图（电源、USB、按键、LED、OLED、矩阵键盘、Flash 分区） |
| `esp32c3-devkit-schematic.kdl` | `esp32c3-devkit-schematic.{svg,png}` | ESP32-C3 devkit 逻辑连接图（USB Serial/JTAG、BOOT、天线/BLE、安全策略、分区表；同系列芯片引脚差异见 docs/esp32.md） |
| `architecture-overview.kdl` | `architecture-overview.{svg,png}` | 软件 + 板级抽象总览（主机 → 传输 → Router → Authenticator → 端口 → 板级 → 具体实现） |
| `ch32v307-pn532-schematic.kdl` | `ch32v307-pn532-schematic.{svg,png}` | CH32V307 + PN532 NFC 板逻辑连接图（USART3 HSU 接线、DIP 配置、USB、按键/LED、供电去耦与协议要点） |

> 板级图是**逻辑连接图**：按固件实际使用的 GPIO/外设映射绘制，不包含物理封装引脚号、
> 去耦细节和调试口；精确接线与约束见 [`../ch32v203.md`](../ch32v203.md) 与
> [`../esp32.md`](../esp32.md)。

## 渲染

```sh
just schematics                       # 等价于下面这条命令
cargo run -q -p librekey-schematic -- render docs/schematics/*.kdl --out-dir docs/schematics
```

* 每个 `<name>.kdl` 产出 `<name>.svg` 与 `<name>.png`（`--no-png` 可只出 SVG）。
* `--style NAME` 临时覆盖 KDL 里的 `style`；`--themes paper,blueprint,dark,mono,pinout,sketch,pixel`（或 `all`）
  用多种样式各出一份，文件名为 `<stem>-<style>.<ext>`。
* `librekey-schematic styles` 列出内置主题；`librekey-schematic check [--style NAME] <file.kdl>...`
  只做解析/渲染校验，不写文件。
* PNG 由本机 headless Chrome/Chromium 把 SVG 栅格化为与画布同尺寸的图片：
  优先使用 `$CHROME`，其次 `/Applications/Google Chrome.app/...`，再其次从 `PATH`
  查找 `google-chrome`/`chromium`/`msedge`。找不到时只输出 SVG 并给出提示。
* 渲染器仅依赖官方 `kdl` crate（KDL v2，`default-features = false`）+ `std`。

## 视觉样式（themes）

渲染器内置 7 种主题，KDL 里用 `style="…"`（或 `theme="…"`）选择，未指定时默认 `paper`。
**本仓库的文档图（`docs/schematics/*.kdl`）统一写入 `style="pixel"`，即文档默认采用 8-bit 像素风渲染**；
`just schematics` 生成的 `ch32v203-ref-schematic` / `esp32c3-devkit-schematic` / `architecture-overview` /
`ch32v307-pn532-schematic` 主图因此都是 `pixel` 风格，其余样式作为对照保存在 `docs/schematics/styles/`。

| 样式 | 别名 | 特点 |
| --- | --- | --- |
| `paper` | `datasheet`、`default` | Datasheet：暖白纸张、深墨文字、细网格 + 图框四角标记、柔和投影 |
| `blueprint` | `blue`、`drafting` | 深蓝底 + 浅青线条、蓝图网格与图框、浅色高亮语义色 |
| `dark` | `slate`、`night` | 深色 IDE 风格，适合屏幕 / 幻灯片 |
| `mono` | `print`、`monochrome`、`bw` | 纯黑白打印 / 线稿风格，无阴影 |
| `pinout` | `poster`、`colorful`、`tag`、`sipeed` | Pinout 海报风：橙色标题横幅 + 描边 badge、淡蓝引脚名 chip、粉彩功能标签、红/黑实心电源与 GND 胶囊（参考 Sipeed Longan Nano pinout 版式） |
| `sketch` | `handdraw`、`handdrawn`、`hand`、`doodle`、`notebook` | 手绘 / 手账风：暖色纸张 + 点阵网格、手写字体栈、图形层经 SVG turbulence 位移滤镜产生手绘抖动（文字层独立不畸变）、无图框 |
| `pixel` | `8bit`、`8-bit`、`pixelart`、`pixel-art`、`nes`、`retro`、`arcade` | 8-bit 像素风：NES 风深色调色板、像素棋盘格背景、缺角阶梯形面板（无圆角）、纯黑硬投影、方块端点/箭头、像素字体栈、粗描边街机边框 |

同一份 KDL 可在命令行切换样式或批量出图：

```sh
cargo run -q -p librekey-schematic -- styles        # 列出主题
cargo run -q -p librekey-schematic -- render docs/schematics/architecture-overview.kdl --style dark --out-dir /tmp/out
just schematics-styles                              # 全部样式输出到 docs/schematics/styles/
```

`just schematics-styles` 生成架构图在 7 种样式下的对照
`styles/architecture-overview-{paper,blueprint,dark,mono,pinout,sketch,pixel}.{svg,png}`，以及
CH32V203 参考板的 pinout / sketch / pixel 样式示例
`styles/ch32v203-ref-schematic-{pinout,sketch,pixel}.{svg,png}`。
深色主题（`blueprint`/`dark`）会把 `*-50/100` 映射为深色底纹、把
`*-800/900/950` 映射为浅色前景文字，因此同一份 KDL 不用改颜色也能保持对比度。

`pinout` 样式额外启用「海报模式」（`Theme::poster`）：

* 页眉改为橙色实心圆角标题横幅 + 右侧白底深描边 badge（橙色文字），副标题在下方，无图框/网格（默认 `grid=#false`）。
* `pin` 的名称渲染为淡蓝圆角 chip（`#e8f1fb` / `#9ec5e8` 描边），`note` 按 `note-color` 语义渲染为粉彩标签（蓝/天蓝/青/绿/琥珀/红/紫/靛）；位置按文字宽度自适应排布。
* `pill` 的 `3V3`/`5V`/`VCC`/`VBUS`/红色网络为红底白字实心胶囊，`GND` 为深色实心胶囊，其余网络为粉彩标签胶囊。
* 面板保持白底彩边卡片，保留柔和投影与标题色条。

`sketch` 手绘样式（`Theme::sketch` + `Theme::dots`）：

* 背景为暖色纸张（`#fbf8ef`）+ 20/100 px 点阵手账网格（`dots` 路径圆点，可用 `grid=#false` 关）。
* 非等宽文字使用手写字体栈 `'Hannotate SC' / 'HanziPen SC' / 'Kaiti SC' / 'Bradley Hand' / … / cursive`（缺失字体按系统回退）。
* 渲染器把图形与文字拆成两层：图形层包裹 `filter="url(#rough)"`（`feTurbulence` + `feDisplacementMap`，scale 3.6）让线框/走线/圆点呈手绘抖动；文字层 `class="labels"` 不经过滤镜，保持清晰。
* 暖色卡片描边、赭色强调条与双线分隔线，无外图框；投影更柔和，叠在抖动滤镜下呈手绘双重边效果。

`pixel` 8-bit 像素样式（`Theme::pixel`）：

* 深靛蓝底色 `#0f1020` + NES 风高饱和强调色（黄 `#fcd800`、天蓝 `#3cbcfc`、亮绿 `#3ad964`、红 `#ff5c4a` 等），`grid=#true` 时绘制 16 px 的像素棋盘格 `<pattern id="pixel-checker">`。
* 面板 / 矩形在保留 `radius` 语义下渲染为 4 px 阶梯缺角的 `<path>`（无圆弧）；图形层 `shape-rendering="crispEdges"`，连线方头、折线斜接。
* 面板投影改为偏移 5 px 的纯黑硬阴影块；圆点 / 端子改用方块；pill 改为方角粗描边标签；箭头改为方块阶梯三角。
* 页眉为描边标题牌 + 硬投影 + 黄色侧条，右上角为硬投影 badge，分隔线为 4 px 粗条；外框为 3 px 粗描边 + 四角黄色角标。
* 文字使用像素字体栈 `'Press Start 2P' / 'Silkscreen' / 'Pixelify Sans' / 'Courier New' / Menlo / 'PingFang SC'`（系统未安装像素字体时按栈回退，仍保持等宽 / 硬朗观感）。

统一版式元素（版式共用，配色随主题变化）：

* 页眉左侧强调条 + 标题/副标题，分隔线带加粗强调段；右上胶囊 badge；页脚居中说明。
* 背景 20 px 细网格 + 100 px 粗网格（主题默认开启，根节点 `grid=#false` 可关）。
* `paper`/`blueprint`/`mono` 额外绘制外图框与四角标记（由主题决定）。
* `panel` 带柔和投影（`mono` 无）与标题前色条（默认跟随 `stroke`，可用 `accent="…"` 覆盖）。
* `pin` 外端点自动叠加小圆焊盘（根节点 `terminals=#false` 可关），统一绘制在连线之上。
* `pill` 底色取主题面板色，深色主题下仍清晰可读。

## KDL 格式速查

根节点是 `schematic width=… height=… [style="paper|blueprint|dark|mono|pinout|sketch|pixel"] [bg="…"]
[grid=#true|#false] [terminals=#true|#false]`，属性字符串必须加引号（KDL v2），
布尔值写作 `#true` / `#false`（`grid`、`terminals`、`mono`、`italic`）。

页面级节点（顺序无关）：`title "…"`、`subtitle "…"`、`badge "…"`、`footer "…"`。

| 节点 | 关键属性 | 说明 |
| --- | --- | --- |
| `panel` | `x y w h title stroke fill sw radius title-size accent subtitle subtitle-color` | 圆角面板 + 标题（`x+28, y+30` 基线，字号默认 15.5）与标题前色条；带投影（主题允许时） |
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
| `pin` | `id side=left/right x y stub name note note-color name-size note-size` | 器件引脚：`x,y` 是**外端点**（叠加焊盘圆点），向内画 `stub` 长度，自动写引脚名/注释；并注册到连线表 |
| `anchor` | `id x y` | 只注册连接点、不绘制（接插件引脚、开关端子、走线拐点等） |
| `wire` | `"from" "to" via="x,y x,y" stroke sw dash` | 从 `from` 引脚/锚点到 `to` 引脚/锚点的折线，`via` 为中间拐点 |
| `group` | — | 仅用于分组组织，子节点按顺序渲染 |

颜色既可用调色板名（`ink`、`muted`、`faint`、`blue`、`sky`、`teal`、`green`、
`amber`、`red`、`purple`、`white/bg/panel`、`slate-100…500`、`blue-50/100/900`、
`indigo-50/100/600/800/900`、`violet-50/600`、`amber-50/100/900`、`teal-50/100/900/950`、
`none`），也可直接写 `#rrggbb`。

示例（最小原理图）：

```kdl
schematic style="blueprint" width=480 height=320 {
    title "Demo"
    pin id="pa0" side="left" x=200 y=180 name="PA0" note="Confirm"
    anchor id="key" x=120 y=180
    button x=70 y=180
    wire "key" "pa0"
}
```

## 测试

`crates/librekey-schematic` 的单测覆盖官方 `kdl` 解析适配、SVG 渲染、pin/wire 解析、
主题切换/样式错误/chrome 开关与错误处理；集成测试 `tests/repo_schematics.rs` 会把本目录
全部 `.kdl` 在 7 种样式下逐一渲染，防止源文件或主题损坏。（`just test` 会一并运行。）
