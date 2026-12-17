#!/usr/bin/env python3
"""Generate vector (SVG) concept sheets for LibreKey passkey physical form factors.

Outputs to docs/design/passkey-styles/:
  overview.svg                 all five form factors on one sheet
  01-usb-a-translucent.svg     translucent USB-A key
  02-usb-c-metal.svg           anodized metal USB-C key
  03-nfc-card.svg              NFC passkey card
  04-keypad-oled-terminal.svg  keypad + OLED pocket terminal (CH32V203 ref board)
  05-round-keyfob.svg          round BLE + NFC keyfob tag

Pure stdlib; hand-authored vector geometry (no external assets, no fonts embedded).
Usage: python3 scripts/gen_passkey_styles.py
"""
from __future__ import annotations

from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "docs" / "design" / "passkey-styles"

# ---------------------------------------------------------------- palette ----
PAPER = "#F4F1EA"
CARD = "#FCFBF8"
CARD_EDGE = "#E3DDD1"
INK = "#1B2230"
MUTED = "#5A6372"
FAINT = "#8C919E"
TEAL = "#0D9488"
TEAL_BRIGHT = "#2DD4BF"
AMBER = "#FFB020"

FONT_SANS = "'PingFang SC','Hiragino Sans GB','Noto Sans SC','Microsoft YaHei',sans-serif"
FONT_MONO = "'SF Mono',Menlo,Consolas,'Courier New',monospace"


# ------------------------------------------------------------ shared defs ----
def shared_defs() -> str:
    return f"""
<defs>
  <pattern id="p-grid" width="32" height="32" patternUnits="userSpaceOnUse">
    <path d="M 32 0 H 0 V 32" fill="none" stroke="#E6E0D3" stroke-width="1"/>
  </pattern>
  <filter id="soft" x="-40%" y="-40%" width="180%" height="180%">
    <feDropShadow dx="0" dy="12" stdDeviation="11" flood-color="#1B2230" flood-opacity="0.20"/>
  </filter>
  <filter id="cardShadow" x="-15%" y="-15%" width="130%" height="140%">
    <feDropShadow dx="0" dy="6" stdDeviation="9" flood-color="#1B2230" flood-opacity="0.09"/>
  </filter>
  <filter id="ledGlow" x="-300%" y="-300%" width="700%" height="700%">
    <feGaussianBlur stdDeviation="2.6"/>
  </filter>
  <radialGradient id="stageGlow">
    <stop offset="0" stop-color="#14B8A6" stop-opacity="0.15"/>
    <stop offset="0.65" stop-color="#14B8A6" stop-opacity="0.05"/>
    <stop offset="1" stop-color="#14B8A6" stop-opacity="0"/>
  </radialGradient>
</defs>"""


# ------------------------------------------------------ 01 USB-A key ---------
def dev_usb_a():
    defs = f"""
<defs>
  <linearGradient id="ua-metal" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#F0F3F6"/><stop offset="0.42" stop-color="#B8C0CA"/>
    <stop offset="0.56" stop-color="#DFE4EA"/><stop offset="1" stop-color="#98A1AC"/>
  </linearGradient>
  <linearGradient id="ua-shell" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#FFFFFF" stop-opacity="0.94"/>
    <stop offset="0.55" stop-color="#DDF2F2" stop-opacity="0.80"/>
    <stop offset="1" stop-color="#A8D6DB" stop-opacity="0.76"/>
  </linearGradient>
  <linearGradient id="ua-pcb" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#127568"/><stop offset="1" stop-color="#0A4A43"/>
  </linearGradient>
  <linearGradient id="ua-gold" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#F8DA82"/><stop offset="1" stop-color="#C68F1E"/>
  </linearGradient>
  <clipPath id="ua-clip"><rect x="4" y="50" width="124" height="250" rx="20"/></clipPath>
</defs>"""
    b = ['<g filter="url(#soft)">']
    # USB-A plug
    b.append('<rect x="18" y="0" width="96" height="56" rx="4" fill="url(#ua-metal)" stroke="#7D8793" stroke-width="1"/>')
    b.append('<rect x="19" y="1" width="94" height="13" rx="3" fill="#FFFFFF" opacity="0.5"/>')
    b.append('<line x1="18" y1="30" x2="114" y2="30" stroke="#7F8A96" stroke-width="0.8" opacity="0.5"/>')
    b.append('<rect x="18" y="33" width="96" height="23" fill="#1B2230" opacity="0.10"/>')
    for hx in (34, 80):
        b.append(f'<rect x="{hx}" y="16" width="18" height="17" rx="1.6" fill="{CARD}" stroke="#69737F" stroke-width="1.2"/>')
    # translucent shell base
    b.append('<rect x="4" y="50" width="124" height="250" rx="20" fill="url(#ua-shell)" stroke="#8FB8BC" stroke-width="1.2"/>')
    # PCB visible through the shell
    b.append('<rect x="16" y="70" width="100" height="188" rx="6" fill="url(#ua-pcb)"/>')
    for i in range(6):
        x = 24 + i * 15.6
        b.append(f'<rect x="{x:.1f}" y="70" width="10.6" height="19" rx="1.4" fill="url(#ua-gold)"/>')
    b.append('<g fill="none" stroke="#42D1B8" stroke-width="1.3" opacity="0.55">')
    b.append('<path d="M33 89 V104 H48"/><path d="M48 89 V98"/><path d="M64 89 V110"/><path d="M80 89 V98"/>')
    b.append('<path d="M95 89 V104 H84"/><path d="M102 89 V112 H88"/>')
    b.append('<path d="M36 162 V182 H52 V220"/><path d="M96 162 V180 H80 V220"/><path d="M66 162 V186"/>')
    b.append('</g>')
    # MCU + pins
    b.append('<rect x="44" y="118" width="44" height="44" rx="4" fill="#161B23" stroke="#2C3542" stroke-width="1"/>')
    for i in range(5):
        yy = 124 + i * 7.5
        b.append(f'<rect x="40.5" y="{yy:.1f}" width="3.5" height="3.4" rx="1" fill="#D9B65C"/>')
        b.append(f'<rect x="88" y="{yy:.1f}" width="3.5" height="3.4" rx="1" fill="#D9B65C"/>')
    b.append('<circle cx="53" cy="127" r="2.4" fill="#2DD4BF" opacity="0.9"/>')
    b.append(f'<text x="66" y="146" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" fill="#8B99AA" letter-spacing="0.6">LK</text>')
    # passives
    b.append('<rect x="26" y="178" width="12" height="6" rx="1.2" fill="#C9A85A"/>')
    b.append('<rect x="94" y="190" width="12" height="6" rx="1.2" fill="#C9A85A"/>')
    b.append('<rect x="28" y="200" width="6" height="12" rx="1.2" fill="#1B222C"/>')
    b.append('<rect x="98" y="212" width="6" height="12" rx="1.2" fill="#1B222C"/>')
    # LED
    b.append('<circle cx="66" cy="196" r="8" fill="#FFB020" opacity="0.35" filter="url(#ledGlow)"/>')
    b.append('<circle cx="66" cy="196" r="4" fill="#FFB020" stroke="#7A4E00" stroke-width="0.8"/>')
    # confirm button
    b.append('<rect x="46" y="220" width="40" height="20" rx="6" fill="#1E252F" stroke="#3A4554" stroke-width="1"/>')
    b.append('<rect x="55" y="225" width="22" height="10" rx="5" fill="#333E4D"/>')
    # shell gloss (clipped)
    b.append('<g clip-path="url(#ua-clip)">')
    b.append('<path d="M 8 104 L 78 50 L 112 50 L 30 140 Z" fill="#FFFFFF" opacity="0.30"/>')
    b.append('<path d="M 4 190 L 40 154 L 46 154 L 4 202 Z" fill="#FFFFFF" opacity="0.16"/>')
    b.append('<rect x="4" y="50" width="124" height="250" rx="20" fill="none" stroke="#FFFFFF" stroke-opacity="0.7" stroke-width="2"/>')
    b.append('</g>')
    b.append('<rect x="8.5" y="54.5" width="115" height="241" rx="16" fill="none" stroke="#FFFFFF" stroke-opacity="0.45" stroke-width="1"/>')
    b.append('<rect x="4" y="50" width="124" height="250" rx="20" fill="none" stroke="#7FAEB3" stroke-width="1.2"/>')
    # lanyard hole
    b.append('<circle cx="66" cy="272" r="12.5" fill="none" stroke="#7FAEB3" stroke-width="1.2" opacity="0.9"/>')
    b.append(f'<circle cx="66" cy="272" r="10" fill="{CARD}" stroke="#FFFFFF" stroke-width="1.6"/>')
    b.append('</g>')
    return "\n".join(b), 132, 304, defs


# ------------------------------------------------------ 02 USB-C key ---------
def dev_usb_c():
    defs = f"""
<defs>
  <linearGradient id="uc-metal" x1="0" y1="0" x2="1" y2="0">
    <stop offset="0" stop-color="#8E98A5"/><stop offset="0.3" stop-color="#E8ECF1"/>
    <stop offset="0.62" stop-color="#B4BDC8"/><stop offset="1" stop-color="#7C8794"/>
  </linearGradient>
  <linearGradient id="uc-body" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#4B5666"/><stop offset="0.45" stop-color="#2A323E"/><stop offset="1" stop-color="#151A22"/>
  </linearGradient>
  <linearGradient id="uc-btn" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#3F4A5B"/><stop offset="1" stop-color="#1B222C"/>
  </linearGradient>
  <clipPath id="uc-clip"><rect x="12" y="52" width="108" height="246" rx="22"/></clipPath>
</defs>"""
    b = ['<g filter="url(#soft)">']
    # USB-C plug
    b.append('<rect x="38" y="0" width="56" height="58" rx="21" fill="url(#uc-metal)" stroke="#69737F" stroke-width="1"/>')
    b.append('<rect x="38.7" y="0.7" width="54.6" height="19" rx="16" fill="#FFFFFF" opacity="0.38"/>')
    b.append('<rect x="45" y="7" width="42" height="45" rx="15" fill="#10141B" stroke="#5A6572" stroke-width="0.8"/>')
    b.append('<rect x="61.5" y="10" width="9" height="39" rx="4" fill="#C6CED7"/>')
    b.append('<rect x="64" y="14" width="4" height="31" rx="2" fill="#98A2AE" opacity="0.8"/>')
    # metal body
    b.append('<rect x="12" y="52" width="108" height="246" rx="22" fill="url(#uc-body)" stroke="#0B0E14" stroke-width="1.2"/>')
    b.append('<g clip-path="url(#uc-clip)">')
    b.append('<path d="M 12 140 L 96 52 L 122 52 L 38 200 Z" fill="#FFFFFF" opacity="0.10"/>')
    b.append('<path d="M 12 196 L 56 152 L 60 152 L 12 212 Z" fill="#FFFFFF" opacity="0.07"/>')
    b.append('</g>')
    b.append('<rect x="14.4" y="54.4" width="103.2" height="241.2" rx="20" fill="none" stroke="#7C8A9D" stroke-opacity="0.45" stroke-width="1"/>')
    b.append('<path d="M 20 86 Q 22 62 46 58" fill="none" stroke="#AEB9C8" stroke-opacity="0.6" stroke-width="1.4" stroke-linecap="round"/>')
    # key glyph + wordmark
    b.append('<circle cx="66" cy="102" r="5.6" fill="none" stroke="#2DD4BF" stroke-width="2"/>')
    b.append('<path d="M 66 108 V 121 M 66 114 H 71 M 66 118.5 H 70" fill="none" stroke="#2DD4BF" stroke-width="2" stroke-linecap="round"/>')
    b.append(f'<text x="66" y="142" text-anchor="middle" font-family="{FONT_MONO}" font-size="9.5" letter-spacing="2.2" fill="#9AA7B8">LIBREKEY</text>')
    # LED pinhole
    b.append('<circle cx="66" cy="168" r="7" fill="#FFB020" opacity="0.3" filter="url(#ledGlow)"/>')
    b.append('<circle cx="66" cy="168" r="3" fill="#FFB020"/>')
    b.append('<circle cx="66" cy="168" r="5.4" fill="none" stroke="#566272" stroke-width="0.9"/>')
    # capacitive confirm ring
    b.append('<circle cx="66" cy="204" r="17.5" fill="url(#uc-btn)" stroke="#55637A" stroke-width="1.4"/>')
    b.append('<circle cx="66" cy="204" r="12" fill="none" stroke="#2DD4BF" stroke-opacity="0.55" stroke-width="1.2"/>')
    b.append('<circle cx="66" cy="204" r="4.6" fill="#2DD4BF" opacity="0.85"/>')
    # lanyard hole
    b.append('<circle cx="66" cy="266" r="12" fill="none" stroke="#566272" stroke-width="1.1" opacity="0.7"/>')
    b.append(f'<circle cx="66" cy="266" r="9" fill="{CARD}" stroke="#0B0E14" stroke-width="1.8"/>')
    b.append('</g>')
    return "\n".join(b), 132, 304, defs


# ------------------------------------------------------ 03 NFC card ----------
def dev_card():
    defs = f"""
<defs>
  <linearGradient id="cd-face" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#2E3B54"/><stop offset="0.5" stop-color="#171E2C"/><stop offset="1" stop-color="#0D1119"/>
  </linearGradient>
  <linearGradient id="cd-nfc" x1="0" y1="0" x2="1" y2="0">
    <stop offset="0" stop-color="#5EEAD4"/><stop offset="1" stop-color="#0D9488"/>
  </linearGradient>
  <pattern id="cd-brush" width="9" height="9" patternUnits="userSpaceOnUse" patternTransform="rotate(35)">
    <line x1="0" y1="0" x2="0" y2="9" stroke="#FFFFFF" stroke-opacity="0.04" stroke-width="3"/>
  </pattern>
  <clipPath id="cd-clip"><rect x="0" y="0" width="250" height="154" rx="16"/></clipPath>
</defs>"""
    b = ['<g filter="url(#soft)">']
    b.append('<rect x="0" y="0" width="250" height="154" rx="16" fill="url(#cd-face)" stroke="#070A0F" stroke-width="1.2"/>')
    b.append('<g clip-path="url(#cd-clip)">')
    b.append('<rect x="0" y="0" width="250" height="154" fill="url(#cd-brush)"/>')
    b.append('<path d="M -30 154 L 96 -10 L 150 -10 L 24 154 Z" fill="#FFFFFF" opacity="0.055"/>')
    b.append('<path d="M 96 154 L 222 -10 L 244 -10 L 118 154 Z" fill="#FFFFFF" opacity="0.035"/>')
    b.append('</g>')
    b.append('<rect x="1.4" y="1.4" width="247.2" height="151.2" rx="14.8" fill="none" stroke="#FFFFFF" stroke-opacity="0.14" stroke-width="1"/>')
    # wordmark
    b.append(f'<text x="22" y="48" font-family="{FONT_SANS}" font-size="23" font-weight="700" fill="#F6F8FB">LibreKey</text>')
    b.append('<rect x="22" y="57" width="26" height="3" rx="1.5" fill="#2DD4BF"/>')
    b.append(f'<text x="22" y="79" font-family="{FONT_MONO}" font-size="7.6" letter-spacing="1.3" fill="#90A0B6">FIDO2 · NFC · PASSKEY</text>')
    # NFC emblem (dot + 4 arcs opening left)
    b.append('<circle cx="190" cy="84" r="3" fill="#5EEAD4"/>')
    for r in (8, 14, 20, 26):
        dx, dy = 0.643 * r, 0.766 * r
        b.append(f'<path d="M {190 + dx:.1f} {84 - dy:.1f} A {r} {r} 0 0 1 {190 + dx:.1f} {84 + dy:.1f}" fill="none" stroke="url(#cd-nfc)" stroke-width="2.8" stroke-linecap="round"/>')
    # NFC pill + hint
    b.append('<rect x="22" y="105" width="52" height="22" rx="11" fill="#14B8A6" fill-opacity="0.16" stroke="#2DD4BF" stroke-opacity="0.55" stroke-width="1"/>')
    b.append(f'<text x="48" y="119.8" text-anchor="middle" font-family="{FONT_MONO}" font-size="9.5" font-weight="700" letter-spacing="1.2" fill="#7DF3E3">NFC</text>')
    b.append(f'<text x="84" y="120.5" font-family="{FONT_SANS}" font-size="10.5" fill="#95A3B7">贴靠手机或读卡器</text>')
    # confirm pad + LED
    b.append('<circle cx="224" cy="108" r="9.5" fill="#1C2432" stroke="#4F5E74" stroke-width="1.3"/>')
    b.append('<circle cx="224" cy="108" r="3.8" fill="none" stroke="#2DD4BF" stroke-opacity="0.55" stroke-width="1.1"/>')
    b.append('<circle cx="224" cy="132" r="6.5" fill="#FFB020" opacity="0.3" filter="url(#ledGlow)"/>')
    b.append('<circle cx="224" cy="132" r="2.8" fill="#FFB020"/>')
    b.append('</g>')
    return "\n".join(b), 250, 154, defs


# ------------------------------------------------------ 04 keypad terminal --
def dev_terminal():
    defs = f"""
<defs>
  <linearGradient id="tm-body" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#3D4756"/><stop offset="0.5" stop-color="#1E242E"/><stop offset="1" stop-color="#141920"/>
  </linearGradient>
  <radialGradient id="tm-screen" cx="0.5" cy="0.45" r="0.75">
    <stop offset="0" stop-color="#0D2628"/><stop offset="1" stop-color="#04080B"/>
  </radialGradient>
  <linearGradient id="tm-key" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#374252"/><stop offset="1" stop-color="#242C38"/>
  </linearGradient>
  <linearGradient id="tm-ok" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#15A897"/><stop offset="1" stop-color="#0B7A6F"/>
  </linearGradient>
  <clipPath id="tm-clip"><rect x="8" y="10" width="160" height="312" rx="24"/></clipPath>
</defs>"""
    b = ['<g filter="url(#soft)">']
    b.append('<rect x="8" y="10" width="160" height="312" rx="24" fill="url(#tm-body)" stroke="#090C11" stroke-width="1.2"/>')
    b.append('<g clip-path="url(#tm-clip)">')
    b.append('<path d="M 8 122 L 104 10 L 138 10 L 42 160 Z" fill="#FFFFFF" opacity="0.07"/>')
    b.append('</g>')
    b.append('<rect x="10.4" y="12.4" width="155.2" height="307.2" rx="22" fill="none" stroke="#8493A8" stroke-opacity="0.35" stroke-width="1"/>')
    # USB-C port on top edge
    b.append('<rect x="68" y="3" width="40" height="15" rx="6" fill="#05070A" stroke="#4A5768" stroke-width="1.1"/>')
    b.append('<rect x="76" y="8.5" width="24" height="4" rx="2" fill="#2B3441"/>')
    # brand
    b.append(f'<text x="88" y="39" text-anchor="middle" font-family="{FONT_MONO}" font-size="8" letter-spacing="2.4" fill="#93A2B5">LIBREKEY</text>')
    # OLED
    b.append('<rect x="20" y="46" width="136" height="66" rx="8" fill="#04070A" stroke="#33404F" stroke-width="1.5"/>')
    b.append('<rect x="23" y="49" width="130" height="60" rx="6" fill="url(#tm-screen)"/>')
    b.append(f'<text x="29" y="61" font-family="{FONT_MONO}" font-size="7.5" letter-spacing="1" fill="#5EEAD4">LibreKey</text>')
    b.append(f'<text x="147" y="61" text-anchor="end" font-family="{FONT_MONO}" font-size="6.5" letter-spacing="1" fill="#3E9A90">FIDO2</text>')
    b.append('<line x1="28" y1="66" x2="148" y2="66" stroke="#155E56" stroke-width="0.8"/>')
    b.append(f'<text x="29" y="81" font-family="{FONT_MONO}" font-size="9.5" fill="#D7FAF4">Enter PIN</text>')
    for i in range(6):
        cx = 32 + i * 11
        if i < 3:
            b.append(f'<circle cx="{cx}" cy="95" r="2.8" fill="#5EEAD4"/>')
        else:
            b.append(f'<circle cx="{cx}" cy="95" r="2.8" fill="none" stroke="#2F6F68" stroke-width="1.2"/>')
    b.append(f'<text x="147" y="98" text-anchor="end" font-family="{FONT_MONO}" font-size="6.5" fill="#3E9A90">3/8</text>')
    # 4x3 keypad
    labels = [["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"], ["✕", "0", "✓"]]
    for r, row in enumerate(labels):
        for c, lab in enumerate(row):
            x = 26 + c * 44
            y = 126 + r * 33
            if r == 3 and c == 0:
                fill, stroke, tfill = "#3B2A31", "#6E464D", "#F39A8F"
            elif r == 3 and c == 2:
                fill, stroke, tfill = "url(#tm-ok)", "#5EEAD4", "#F0FDFA"
            else:
                fill, stroke, tfill = "url(#tm-key)", "#4E5C6F", "#E8EDF4"
            sw = "0.9" if (r == 3 and c == 2) else "1"
            b.append(f'<rect x="{x}" y="{y}" width="36" height="26" rx="7" fill="{fill}" stroke="{stroke}" stroke-width="{sw}"/>')
            weight = "700" if (r == 3 and c == 2) else "600"
            b.append(f'<text x="{x + 18}" y="{y + 17.6}" text-anchor="middle" font-family="{FONT_SANS}" font-size="13" font-weight="{weight}" fill="{tfill}">{lab}</text>')
    # LED + lanyard hole
    b.append('<circle cx="88" cy="270" r="7.5" fill="#FFB020" opacity="0.32" filter="url(#ledGlow)"/>')
    b.append('<circle cx="88" cy="270" r="3.4" fill="#FFB020"/>')
    b.append('<circle cx="88" cy="270" r="5.8" fill="none" stroke="#56647A" stroke-width="0.9"/>')
    b.append('<circle cx="88" cy="298" r="11.5" fill="none" stroke="#55647A" stroke-width="1.1" opacity="0.55"/>')
    b.append(f'<circle cx="88" cy="298" r="8.5" fill="{CARD}" stroke="#0A0D12" stroke-width="1.6"/>')
    b.append('</g>')
    return "\n".join(b), 176, 330, defs


# ------------------------------------------------------ 05 round keyfob ------
def dev_coin():
    defs = f"""
<defs>
  <linearGradient id="cn-ring" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#EEF1F4"/><stop offset="0.28" stop-color="#A9B2BC"/>
    <stop offset="0.55" stop-color="#DCE1E6"/><stop offset="0.8" stop-color="#959EA9"/><stop offset="1" stop-color="#C9D0D7"/>
  </linearGradient>
  <linearGradient id="cn-face" x1="0" y1="0" x2="1" y2="1">
    <stop offset="0" stop-color="#313C4D"/><stop offset="0.55" stop-color="#1B212C"/><stop offset="1" stop-color="#12161E"/>
  </linearGradient>
  <linearGradient id="cn-btn" x1="0" y1="0" x2="0" y2="1">
    <stop offset="0" stop-color="#3D4A5D"/><stop offset="1" stop-color="#1C232F"/>
  </linearGradient>
</defs>"""
    b = ['<g filter="url(#soft)">']
    # metal ring
    b.append('<circle cx="104" cy="104" r="96" fill="url(#cn-ring)" stroke="#77828F" stroke-width="1"/>')
    b.append('<circle cx="104" cy="104" r="91" fill="none" stroke="#FFFFFF" stroke-opacity="0.35" stroke-width="1.2"/>')
    b.append('<circle cx="104" cy="104" r="79.5" fill="none" stroke="#5E6977" stroke-opacity="0.5" stroke-width="1"/>')
    # inner face
    b.append('<circle cx="104" cy="104" r="76" fill="url(#cn-face)" stroke="#0A0E14" stroke-width="2"/>')
    b.append('<path d="M 42 60 A 74 74 0 0 1 144 38" fill="none" stroke="#FFFFFF" stroke-opacity="0.18" stroke-width="2" stroke-linecap="round"/>')
    # lanyard hole through ring
    b.append(f'<circle cx="104" cy="20" r="7" fill="{CARD}" stroke="#6F7A88" stroke-width="1.3"/>')
    # status LED
    b.append('<circle cx="104" cy="52" r="6.5" fill="#FFB020" opacity="0.32" filter="url(#ledGlow)"/>')
    b.append('<circle cx="104" cy="52" r="2.8" fill="#FFB020"/>')
    # LED ring + touch pad + keyhole glyph
    b.append('<circle cx="104" cy="104" r="37" fill="none" stroke="#2DD4BF" stroke-width="5" opacity="0.28" filter="url(#ledGlow)"/>')
    b.append('<circle cx="104" cy="104" r="37" fill="none" stroke="#2DD4BF" stroke-width="2" opacity="0.9"/>')
    b.append('<circle cx="104" cy="104" r="31" fill="url(#cn-btn)" stroke="#5C6B80" stroke-width="1.4"/>')
    b.append('<circle cx="104" cy="99" r="6.5" fill="#E8EDF4"/>')
    b.append('<path d="M 100 103 L 108 103 L 111.5 118 L 96.5 118 Z" fill="#E8EDF4"/>')
    # engraved arc text
    b.append('<path id="cn-arc" d="M 42 104 A 62 62 0 0 0 166 104" fill="none"/>')
    b.append(f'<text font-family="{FONT_MONO}" font-size="7.6" letter-spacing="1.6" fill="#A6B5C8"><textPath href="#cn-arc" xlink:href="#cn-arc" startOffset="50%" text-anchor="middle">LIBREKEY · BLE + NFC · PASSKEY</textPath></text>')
    b.append('</g>')
    return "\n".join(b), 208, 208, defs


# ------------------------------------------------------------ device table ---
DEVICES = [
    {
        "key": "usb_a",
        "file": "01-usb-a-translucent",
        "num": "01",
        "tag": "USB-A · NFC",
        "name": "透明 USB-A 钥匙",
        "en": "TRANSLUCENT USB-A KEY",
        "desc": ["透明 PC 壳露出 PCB，直插即用；", "带挂孔、确认键与状态 LED。"],
        "bullets": ["USB-A + NFC", "透明 PC 壳，可见 PCB", "挂孔 · 确认键 · 状态 LED", "参考尺寸 52 × 18 × 8.5 mm"],
        "spec": "USB-A · NFC · 挂孔 · 确认键",
        "dims": "52 × 18 × 8.5 mm",
        "scale": 1.0,
        "fn": dev_usb_a,
    },
    {
        "key": "usb_c",
        "file": "02-usb-c-metal",
        "num": "02",
        "tag": "USB-C · NFC",
        "name": "金属 USB-C 钥匙",
        "en": "ANODIZED USB-C KEY",
        "desc": ["阳极氧化铝一体机身，超薄无盖；", "触控确认环，挂孔收尾。"],
        "bullets": ["USB-C + NFC", "阳极氧化铝一体机身", "触控确认 · 挂孔", "参考尺寸 42 × 17 × 7.5 mm"],
        "spec": "USB-C · NFC · 触控确认",
        "dims": "42 × 17 × 7.5 mm",
        "scale": 1.0,
        "fn": dev_usb_c,
    },
    {
        "key": "card",
        "file": "03-nfc-card",
        "num": "03",
        "tag": "NFC · 卡片",
        "name": "NFC 感应卡",
        "en": "NFC PASSKEY CARD",
        "desc": ["卡片形态，贴靠手机或读卡器即可；", "无需插拔，适合放钱包随身带。"],
        "bullets": ["NFC 免插拔感应", "贴靠手机或读卡器", "哑光卡面 · 状态 LED", "参考尺寸 85.6 × 54 × 0.84 mm"],
        "spec": "NFC · 免插拔 · 薄卡",
        "dims": "85.6 × 54 × 0.84 mm",
        "scale": 0.92,
        "fn": dev_card,
    },
    {
        "key": "terminal",
        "file": "04-keypad-oled-terminal",
        "num": "04",
        "tag": "OLED · 键盘",
        "name": "键盘屏终端",
        "en": "KEYPAD + OLED TERMINAL",
        "desc": ["4×3 物理键盘 + 128×64 OLED，", "板载输入 PIN，不依赖主机键盘。"],
        "bullets": ["USB-C 接口 · 4×3 物理键盘", "128×64 OLED 屏", "板载 PIN 输入（不依赖主机）", "参考尺寸 80 × 44 × 12 mm"],
        "spec": "USB-C · 4×3 键盘 · OLED",
        "dims": "80 × 44 × 12 mm",
        "scale": 1.0,
        "fn": dev_terminal,
    },
    {
        "key": "coin",
        "file": "05-round-keyfob",
        "num": "05",
        "tag": "BLE · NFC",
        "name": "钥匙扣圆币",
        "en": "ROUND KEYFOB TAG",
        "desc": ["无接口圆币挂件，BLE + NFC 双通道；", "单键确认，环灯提示状态。"],
        "bullets": ["BLE + NFC 双通道", "无接口圆币，单键确认", "环灯状态提示 · 挂孔", "参考尺寸 Ø 38 × 8.5 mm"],
        "spec": "BLE · NFC · 单键 · 环灯",
        "dims": "Ø 38 × 8.5 mm",
        "scale": 1.0,
        "fn": dev_coin,
    },
]

for _d in DEVICES:
    _d["svg"], _d["w"], _d["h"], _d["defs"] = _d["fn"]()


def place(dev, cx, cy, scale):
    x = cx - dev["w"] * scale / 2
    y = cy - dev["h"] * scale / 2
    return f'<g transform="translate({x:.1f},{y:.1f}) scale({scale})">\n{dev["svg"]}\n</g>'


# --------------------------------------------------------------- overview ----
def build_overview() -> str:
    W, H = 1600, 948
    p = []
    p.append(f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{W}" height="{H}" viewBox="0 0 {W} {H}">')
    p.append(shared_defs())
    for d in DEVICES:
        p.append(d["defs"])
    p.append(f'<rect width="{W}" height="{H}" fill="{PAPER}"/>')
    p.append(f'<rect width="{W}" height="{H}" fill="url(#p-grid)"/>')
    # header
    p.append(f'<rect x="48" y="42" width="5" height="48" rx="2.5" fill="{TEAL}"/>')
    p.append(f'<text x="66" y="66" font-family="{FONT_SANS}" font-size="31" font-weight="700" fill="{INK}">LibreKey Passkey 物理形态概念</text>')
    p.append(f'<text x="66" y="92" font-family="{FONT_SANS}" font-size="13.5" fill="#6B7280">五种硬件形态方案 · 正面矢量示意 · 不按比例，尺寸为参考值</text>')
    p.append('<rect x="1404" y="50" width="148" height="30" rx="15" fill="#E4F4F2" stroke="#8FD8CF" stroke-width="1.2"/>')
    p.append(f'<text x="1478" y="69.5" text-anchor="middle" font-family="{FONT_MONO}" font-size="11" letter-spacing="1.2" fill="#0B7268">SVG · VECTOR v1</text>')
    p.append('<line x1="48" y1="120" x2="1552" y2="120" stroke="#D8D1C2" stroke-width="1.2"/>')

    # cards
    card_y, card_w, card_h = 146, 284, 706
    gap = 21
    x0 = (W - (5 * card_w + 4 * gap)) / 2
    for i, d in enumerate(DEVICES):
        x = x0 + i * (card_w + gap)
        cx = x + card_w / 2
        p.append(f'<rect x="{x}" y="{card_y}" width="{card_w}" height="{card_h}" rx="18" fill="{CARD}" stroke="{CARD_EDGE}" stroke-width="1.2" filter="url(#cardShadow)"/>')
        # number chip + tag
        p.append(f'<rect x="{x + 18}" y="{card_y + 18}" width="36" height="24" rx="8" fill="{INK}"/>')
        p.append(f'<text x="{x + 36}" y="{card_y + 34.5}" text-anchor="middle" font-family="{FONT_MONO}" font-size="11.5" font-weight="700" fill="#F7F5EF">{d["num"]}</text>')
        p.append(f'<text x="{x + card_w - 18}" y="{card_y + 35}" text-anchor="end" font-family="{FONT_MONO}" font-size="10" letter-spacing="1.1" fill="{FAINT}">{d["tag"]}</text>')
        # stage glow + device
        cy = card_y + 232
        p.append(f'<circle cx="{cx:.1f}" cy="{cy}" r="118" fill="url(#stageGlow)"/>')
        p.append(place(d, cx, cy, d["scale"]))
        # dimension caption
        dy = card_y + 440
        p.append(f'<line x1="{x + 34}" y1="{dy}" x2="{cx - 74:.1f}" y2="{dy}" stroke="#DDD6C8" stroke-width="1"/>')
        p.append(f'<line x1="{cx + 74:.1f}" y1="{dy}" x2="{x + card_w - 34}" y2="{dy}" stroke="#DDD6C8" stroke-width="1"/>')
        p.append(f'<line x1="{x + 34}" y1="{dy - 4}" x2="{x + 34}" y2="{dy + 4}" stroke="#DDD6C8" stroke-width="1"/>')
        p.append(f'<line x1="{x + card_w - 34}" y1="{dy - 4}" x2="{x + card_w - 34}" y2="{dy + 4}" stroke="#DDD6C8" stroke-width="1"/>')
        p.append(f'<text x="{cx:.1f}" y="{dy + 4}" text-anchor="middle" font-family="{FONT_MONO}" font-size="10.5" fill="#7C8290" letter-spacing="0.4">{d["dims"]}</text>')
        # footer text
        ty = card_y + 512
        p.append(f'<text x="{x + 22}" y="{ty}" font-family="{FONT_SANS}" font-size="20" font-weight="700" fill="{INK}">{d["name"]}</text>')
        p.append(f'<text x="{x + 22}" y="{ty + 25}" font-family="{FONT_MONO}" font-size="9.5" letter-spacing="1.5" fill="{TEAL}">{d["en"]}</text>')
        p.append(f'<text x="{x + 22}" y="{ty + 60}" font-family="{FONT_SANS}" font-size="12.5" fill="{MUTED}">{d["desc"][0]}</text>')
        p.append(f'<text x="{x + 22}" y="{ty + 80}" font-family="{FONT_SANS}" font-size="12.5" fill="{MUTED}">{d["desc"][1]}</text>')
        p.append(f'<line x1="{x + 22}" y1="{ty + 104}" x2="{x + card_w - 22}" y2="{ty + 104}" stroke="#EAE4D8" stroke-width="1"/>')
        p.append(f'<circle cx="{x + 27}" cy="{ty + 132}" r="2.6" fill="{TEAL_BRIGHT}"/>')
        p.append(f'<text x="{x + 38}" y="{ty + 136}" font-family="{FONT_SANS}" font-size="11.5" fill="#6E7583">{d["spec"]}</text>')

    # footer
    p.append(f'<text x="{W / 2:.0f}" y="904" text-anchor="middle" font-family="{FONT_MONO}" font-size="10.5" letter-spacing="1.2" fill="#9A9FA9">LIBREKEY · PASSKEY PHYSICAL FORM-FACTOR CONCEPTS · GENERATED VECTOR (SVG)</text>')
    p.append('</svg>')
    return "\n".join(p)


# ------------------------------------------------------ standalone sheet -----
def build_single(d: dict) -> str:
    W, H = 640, 892
    stage_x, stage_y, stage_w, stage_h = 60, 136, 520, 424
    stage_cx = stage_x + stage_w / 2
    stage_cy = stage_y + stage_h / 2
    # fit device into stage at a comfortable scale
    max_w, max_h = stage_w - 110, stage_h - 60
    fit = min(max_w / d["w"], max_h / d["h"])
    scale = round(fit * 2) / 2  # keep to 0.5 steps for crisp geometry
    scale = min(scale, fit)

    p = []
    p.append(f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{W}" height="{H}" viewBox="0 0 {W} {H}">')
    p.append(shared_defs())
    p.append(d["defs"])
    p.append(f'<rect width="{W}" height="{H}" fill="{PAPER}"/>')
    p.append(f'<rect width="{W}" height="{H}" fill="url(#p-grid)"/>')
    # header
    p.append(f'<rect x="60" y="38" width="4" height="34" rx="2" fill="{TEAL}"/>')
    p.append(f'<text x="76" y="56" font-family="{FONT_SANS}" font-size="15" font-weight="600" fill="{INK}">LibreKey · Passkey 物理形态</text>')
    p.append(f'<text x="76" y="74" font-family="{FONT_MONO}" font-size="9.5" letter-spacing="1.4" fill="{FAINT}">FORM-FACTOR CONCEPT · VECTOR</text>')
    p.append(f'<rect x="500" y="40" width="80" height="28" rx="14" fill="{INK}"/>')
    p.append(f'<text x="540" y="58.5" text-anchor="middle" font-family="{FONT_MONO}" font-size="11" font-weight="700" fill="#F7F5EF">{d["num"]} / 05</text>')
    # stage card
    p.append(f'<rect x="{stage_x}" y="{stage_y}" width="{stage_w}" height="{stage_h}" rx="26" fill="{CARD}" stroke="{CARD_EDGE}" stroke-width="1.2" filter="url(#cardShadow)"/>')
    p.append(f'<circle cx="{stage_cx:.1f}" cy="{stage_cy:.1f}" r="185" fill="url(#stageGlow)"/>')
    p.append(place(d, stage_cx, stage_cy, scale))
    # title block
    p.append(f'<text x="60" y="616" font-family="{FONT_SANS}" font-size="28" font-weight="700" fill="{INK}">{d["name"]}</text>')
    p.append(f'<text x="60" y="642" font-family="{FONT_MONO}" font-size="10.5" letter-spacing="1.7" fill="{TEAL}">{d["en"]}</text>')
    p.append(f'<text x="60" y="676" font-family="{FONT_SANS}" font-size="14.5" fill="{MUTED}">{d["desc"][0]}</text>')
    p.append(f'<text x="60" y="698" font-family="{FONT_SANS}" font-size="14.5" fill="{MUTED}">{d["desc"][1]}</text>')
    p.append('<line x1="60" y1="724" x2="580" y2="724" stroke="#DDD6C8" stroke-width="1"/>')
    # spec bullets
    for i, item in enumerate(d["bullets"]):
        yy = 752 + i * 24
        p.append(f'<circle cx="66" cy="{yy - 4.5}" r="3" fill="{TEAL_BRIGHT}"/>')
        p.append(f'<text x="80" y="{yy}" font-family="{FONT_SANS}" font-size="13" fill="#4A5262">{item}</text>')
    # footer
    p.append(f'<text x="{W / 2:.0f}" y="866" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" letter-spacing="1.1" fill="#9A9FA9">LIBREKEY · CONCEPT SHEET · NOT TO SCALE</text>')
    p.append('</svg>')
    return "\n".join(p)


# ==================================================== views: side + exploded ==
DIM = "#5E6C82"
DIMTXT = "#4A5262"


def _halo(bg=CARD):
    return f'paint-order="stroke" stroke="{bg}" stroke-width="4" stroke-linejoin="round"'


def dim_h(x1, x2, y, label, ext_y=None, bg=CARD, fs=10.5):
    p = []
    if ext_y is not None:
        p.append(f'<line x1="{x1:.1f}" y1="{ext_y + 4:.1f}" x2="{x1:.1f}" y2="{y + 6:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
        p.append(f'<line x1="{x2:.1f}" y1="{ext_y + 4:.1f}" x2="{x2:.1f}" y2="{y + 6:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
    p.append(f'<line x1="{x1:.1f}" y1="{y:.1f}" x2="{x2:.1f}" y2="{y:.1f}" stroke="{DIM}" stroke-width="1"/>')
    p.append(f'<polygon points="{x1:.1f},{y:.1f} {x1 + 7:.1f},{y - 2.8:.1f} {x1 + 7:.1f},{y + 2.8:.1f}" fill="{DIM}"/>')
    p.append(f'<polygon points="{x2:.1f},{y:.1f} {x2 - 7:.1f},{y - 2.8:.1f} {x2 - 7:.1f},{y + 2.8:.1f}" fill="{DIM}"/>')
    p.append(f'<text x="{(x1 + x2) / 2:.1f}" y="{y - 5:.1f}" text-anchor="middle" font-family="{FONT_MONO}" font-size="{fs}" fill="{DIMTXT}" {_halo(bg)}>{label}</text>')
    return "\n".join(p)


def dim_v(x, y1, y2, label, ext_x, bg=CARD, fs=10.5):
    p = []
    if ext_x is not None:
        p.append(f'<line x1="{ext_x - 4:.1f}" y1="{y1:.1f}" x2="{x - 6:.1f}" y2="{y1:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
        p.append(f'<line x1="{ext_x - 4:.1f}" y1="{y2:.1f}" x2="{x - 6:.1f}" y2="{y2:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
    p.append(f'<line x1="{x:.1f}" y1="{y1:.1f}" x2="{x:.1f}" y2="{y2:.1f}" stroke="{DIM}" stroke-width="1"/>')
    p.append(f'<polygon points="{x:.1f},{y1:.1f} {x - 2.8:.1f},{y1 + 7:.1f} {x + 2.8:.1f},{y1 + 7:.1f}" fill="{DIM}"/>')
    p.append(f'<polygon points="{x:.1f},{y2:.1f} {x - 2.8:.1f},{y2 - 7:.1f} {x + 2.8:.1f},{y2 - 7:.1f}" fill="{DIM}"/>')
    tx, ty = x - 8, (y1 + y2) / 2
    p.append(f'<text x="{tx:.1f}" y="{ty:.1f}" text-anchor="middle" transform="rotate(-90 {tx:.1f} {ty:.1f})" font-family="{FONT_MONO}" font-size="{fs}" fill="{DIMTXT}" {_halo(bg)}>{label}</text>')
    return "\n".join(p)


def dim_small_h(x1, x2, y, label, ext_y, bg=CARD, fs=10):
    p = []
    if ext_y is not None:
        p.append(f'<line x1="{x1:.1f}" y1="{ext_y + 4:.1f}" x2="{x1:.1f}" y2="{y + 6:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
        p.append(f'<line x1="{x2:.1f}" y1="{ext_y + 4:.1f}" x2="{x2:.1f}" y2="{y + 6:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
    p.append(f'<line x1="{x1 - 8:.1f}" y1="{y:.1f}" x2="{x2 + 8:.1f}" y2="{y:.1f}" stroke="{DIM}" stroke-width="1"/>')
    p.append(f'<polygon points="{x1:.1f},{y:.1f} {x1 - 7:.1f},{y - 2.8:.1f} {x1 - 7:.1f},{y + 2.8:.1f}" fill="{DIM}"/>')
    p.append(f'<polygon points="{x2:.1f},{y:.1f} {x2 + 7:.1f},{y - 2.8:.1f} {x2 + 7:.1f},{y + 2.8:.1f}" fill="{DIM}"/>')
    p.append(f'<text x="{x2 + 13:.1f}" y="{y + 3.6:.1f}" font-family="{FONT_MONO}" font-size="{fs}" fill="{DIMTXT}" {_halo(bg)}>{label}</text>')
    return "\n".join(p)


def dim_small_v(x, y1, y2, label, ext_x, bg=CARD, fs=10):
    p = []
    if ext_x is not None:
        p.append(f'<line x1="{ext_x + 4:.1f}" y1="{y1:.1f}" x2="{x + 6:.1f}" y2="{y1:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
        p.append(f'<line x1="{ext_x + 4:.1f}" y1="{y2:.1f}" x2="{x + 6:.1f}" y2="{y2:.1f}" stroke="{DIM}" stroke-width="0.8" opacity="0.55"/>')
    p.append(f'<line x1="{x:.1f}" y1="{y1 - 8:.1f}" x2="{x:.1f}" y2="{y2 + 8:.1f}" stroke="{DIM}" stroke-width="1"/>')
    p.append(f'<polygon points="{x:.1f},{y1:.1f} {x - 2.8:.1f},{y1 - 7:.1f} {x + 2.8:.1f},{y1 - 7:.1f}" fill="{DIM}"/>')
    p.append(f'<polygon points="{x:.1f},{y2:.1f} {x - 2.8:.1f},{y2 + 7:.1f} {x + 2.8:.1f},{y2 + 7:.1f}" fill="{DIM}"/>')
    p.append(f'<text x="{x + 12:.1f}" y="{(y1 + y2) / 2 + 3.6:.1f}" font-family="{FONT_MONO}" font-size="{fs}" fill="{DIMTXT}" {_halo(bg)}>{label}</text>')
    return "\n".join(p)


# ------------------------------------------------------------ side: 01 -------
def side_usb_a():
    b = [
        '<defs>'
        '<linearGradient id="sa-metal" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#EEF1F4"/><stop offset="0.5" stop-color="#B8C0CA"/><stop offset="1" stop-color="#98A1AC"/>'
        '</linearGradient>'
        '<linearGradient id="sa-shell" x1="0" y1="0" x2="1" y2="0">'
        '<stop offset="0" stop-color="#FFFFFF" stop-opacity="0.92"/><stop offset="0.5" stop-color="#D9F0F1" stop-opacity="0.82"/>'
        '<stop offset="1" stop-color="#A8D6DB" stop-opacity="0.78"/>'
        '</linearGradient>'
        '<clipPath id="sa-clip"><rect x="7" y="50" width="26" height="250" rx="13"/></clipPath>'
        '</defs>',
        '<rect x="15.5" y="0" width="9" height="56" rx="2" fill="url(#sa-metal)" stroke="#7D8793" stroke-width="1"/>',
        '<line x1="15.5" y1="30" x2="24.5" y2="30" stroke="#7F8A96" stroke-width="0.7" opacity="0.7"/>',
        '<rect x="7" y="50" width="26" height="250" rx="13" fill="url(#sa-shell)" stroke="#7FAEB3" stroke-width="1.2"/>',
        # PCB edge
        '<rect x="14.5" y="70" width="11" height="188" rx="2" fill="#0F5B4E" stroke="#0A443E" stroke-width="0.8"/>',
        '<rect x="14.5" y="70" width="11" height="7" fill="#D9B65C"/>',
        '<rect x="16" y="118" width="8" height="40" rx="1.5" fill="#1B222C"/>',
        '<circle cx="20" cy="196" r="2.2" fill="#FFB020"/>',
        # shell gloss clipped
        '<g clip-path="url(#sa-clip)">'
        '<rect x="10.5" y="54" width="4.5" height="238" rx="2.2" fill="#FFFFFF" opacity="0.55"/>'
        '<rect x="7" y="50" width="26" height="250" rx="13" fill="none" stroke="#FFFFFF" stroke-opacity="0.65" stroke-width="1.8"/>'
        '</g>',
        # confirm button nub
        '<rect x="3.5" y="222" width="6" height="17" rx="3" fill="#2E3846" stroke="#55647A" stroke-width="0.9"/>',
        # hidden lanyard hole
        '<path d="M 8.5 262 H 31.5 M 8.5 282 H 31.5" stroke="#4F5F70" stroke-width="0.9" stroke-dasharray="3 2.5" opacity="0.7" fill="none"/>',
    ]
    return "\n".join(b), 40, 304


# ------------------------------------------------------------ side: 02 -------
def side_usb_c():
    b = [
        '<defs>'
        '<linearGradient id="sb-metal" x1="0" y1="0" x2="1" y2="0">'
        '<stop offset="0" stop-color="#8E98A5"/><stop offset="0.35" stop-color="#E8ECF1"/><stop offset="0.7" stop-color="#B4BDC8"/>'
        '<stop offset="1" stop-color="#7C8794"/>'
        '</linearGradient>'
        '<linearGradient id="sb-body" x1="0" y1="0" x2="1" y2="0">'
        '<stop offset="0" stop-color="#4B5666"/><stop offset="0.5" stop-color="#262E3A"/><stop offset="1" stop-color="#141920"/>'
        '</linearGradient>'
        '</defs>',
        '<rect x="9" y="0" width="18" height="58" rx="8" fill="url(#sb-metal)" stroke="#69737F" stroke-width="1"/>',
        '<line x1="18" y1="9" x2="18" y2="49" stroke="#6F7A87" stroke-width="2.2" stroke-linecap="round" opacity="0.55"/>',
        '<rect x="4" y="52" width="28" height="246" rx="13" fill="url(#sb-body)" stroke="#0B0E14" stroke-width="1.2"/>',
        '<line x1="8" y1="80" x2="8" y2="274" stroke="#7C8A9D" stroke-width="1.4" opacity="0.5" stroke-linecap="round"/>',
        '<rect x="4" y="52" width="28" height="246" rx="13" fill="none" stroke="#FFFFFF" stroke-opacity="0.10" stroke-width="1"/>',
        # touch button protrusion
        '<rect x="1.5" y="190" width="4.5" height="28" rx="2.2" fill="#2A323E" stroke="#55637A" stroke-width="0.9"/>',
        # hidden lanyard hole
        '<path d="M 6 257 H 30 M 6 275 H 30" stroke="#4F5F70" stroke-width="0.9" stroke-dasharray="3 2.5" opacity="0.7" fill="none"/>',
    ]
    return "\n".join(b), 36, 304


# ------------------------------------------------------------ side: 03 -------
def side_card():
    b = [
        '<defs>'
        '<linearGradient id="sc-edge" x1="0" y1="0" x2="0" y2="1">'
        '<stop offset="0" stop-color="#3A4763"/><stop offset="0.5" stop-color="#1D2534"/><stop offset="1" stop-color="#11151D"/>'
        '</linearGradient>'
        '</defs>',
        '<rect x="0" y="70" width="250" height="14" rx="7" fill="url(#sc-edge)" stroke="#0A0E14" stroke-width="1.2"/>',
        '<line x1="6" y1="73.4" x2="244" y2="73.4" stroke="#FFFFFF" stroke-opacity="0.22" stroke-width="1"/>',
        '<line x1="6" y1="80.4" x2="244" y2="80.4" stroke="#C98A3C" stroke-width="0.9" stroke-dasharray="6 3" opacity="0.85"/>',
        '<line x1="6" y1="83.2" x2="244" y2="83.2" stroke="#000000" stroke-opacity="0.35" stroke-width="1"/>',
    ]
    return "\n".join(b), 250, 154


# ------------------------------------------------------------ side: 04 -------
def side_terminal():
    b = [
        '<rect x="7" y="10" width="30" height="312" rx="14" fill="url(#tm-body)" stroke="#090C11" stroke-width="1.2"/>',
        '<rect x="9.2" y="12.2" width="25.6" height="307.6" rx="12" fill="none" stroke="#7C8A9D" stroke-opacity="0.35" stroke-width="1"/>',
        # USB-C port on the top face
        '<rect x="15" y="6" width="14" height="8" rx="2.5" fill="#05070A" stroke="#4A5768" stroke-width="1"/>',
        # OLED glass flush with the front face
        '<line x1="7" y1="48" x2="7" y2="110" stroke="#5EEAD4" stroke-width="1.6" opacity="0.55"/>',
    ]
    # protruding keypad keys (front face = left)
    for r in range(4):
        y = 126 + r * 33 + 4
        b.append(f'<rect x="3.2" y="{y}" width="5" height="18" rx="2.4" fill="url(#tm-key)" stroke="#4E5C6F" stroke-width="0.9"/>')
    # hidden lanyard hole
    b.append('<path d="M 8 289.5 H 36 M 8 306.5 H 36" stroke="#4F5F70" stroke-width="0.9" stroke-dasharray="3 2.5" opacity="0.7" fill="none"/>')
    return "\n".join(b), 44, 330


# ------------------------------------------------------------ side: 05 -------
def side_coin():
    b = [
        '<rect x="5" y="8" width="24" height="192" rx="12" fill="url(#cn-ring)" stroke="#77828F" stroke-width="1"/>',
        '<rect x="9" y="14" width="16" height="180" rx="8" fill="url(#cn-face)" opacity="0.92"/>',
        '<line x1="17" y1="18" x2="17" y2="190" stroke="#4C5868" stroke-width="0.8" opacity="0.7"/>',
        # LED ring visible on the front face edge
        '<line x1="6.5" y1="92" x2="6.5" y2="116" stroke="#2DD4BF" stroke-width="2.2" stroke-linecap="round"/>',
        # touch button protrusion
        '<rect x="27" y="88" width="4.5" height="32" rx="2.2" fill="#2A323E" stroke="#55637A" stroke-width="0.9"/>',
        # hidden lanyard hole
        '<path d="M 7 13 H 27 M 7 27 H 27" stroke="#4F5F70" stroke-width="0.9" stroke-dasharray="3 2.5" opacity="0.7" fill="none"/>',
    ]
    return "\n".join(b), 34, 208


# ------------------------------------------------------- exploded: 01 --------
def layers_usb_a():
    front = [
        '<rect x="4" y="50" width="124" height="250" rx="20" fill="url(#ua-shell)" fill-opacity="0.62" stroke="#8FB8BC" stroke-width="1.4"/>',
        '<rect x="10" y="56" width="112" height="238" rx="15" fill="none" stroke="#FFFFFF" stroke-opacity="0.7" stroke-width="1"/>',
        '<path d="M 10 108 L 78 52 L 110 52 L 32 142 Z" fill="#FFFFFF" opacity="0.28"/>',
        '<rect x="4" y="50" width="124" height="250" rx="20" fill="none" stroke="#FFFFFF" stroke-opacity="0.65" stroke-width="2"/>',
        '<circle cx="66" cy="272" r="12.5" fill="none" stroke="#7FAEB3" stroke-width="1.2"/>',
        f'<circle cx="66" cy="272" r="10" fill="{CARD}" stroke="#FFFFFF" stroke-width="1.6"/>',
    ]
    pcb = [
        '<rect x="18" y="0" width="96" height="56" rx="4" fill="url(#ua-metal)" stroke="#7D8793" stroke-width="1"/>',
        '<rect x="19" y="1" width="94" height="13" rx="3" fill="#FFFFFF" opacity="0.5"/>',
        f'<rect x="34" y="16" width="18" height="17" rx="1.6" fill="{CARD}" stroke="#69737F" stroke-width="1.2"/>',
        f'<rect x="80" y="16" width="18" height="17" rx="1.6" fill="{CARD}" stroke="#69737F" stroke-width="1.2"/>',
        '<rect x="16" y="70" width="100" height="188" rx="6" fill="url(#ua-pcb)"/>',
    ]
    for i in range(6):
        x = 24 + i * 15.6
        pcb.append(f'<rect x="{x:.1f}" y="70" width="10.6" height="19" rx="1.4" fill="url(#ua-gold)"/>')
    pcb += [
        '<g fill="none" stroke="#42D1B8" stroke-width="1.3" opacity="0.55">'
        '<path d="M33 89 V104 H48"/><path d="M64 89 V110"/><path d="M95 89 V104 H84"/>'
        '<path d="M36 162 V182 H52 V220"/><path d="M96 162 V180 H80 V220"/></g>',
        '<rect x="44" y="118" width="44" height="44" rx="4" fill="#161B23" stroke="#2C3542" stroke-width="1"/>',
        f'<text x="66" y="146" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" fill="#8B99AA">LK</text>',
        '<circle cx="66" cy="196" r="8" fill="#FFB020" opacity="0.35" filter="url(#ledGlow)"/>',
        '<circle cx="66" cy="196" r="4" fill="#FFB020" stroke="#7A4E00" stroke-width="0.8"/>',
        '<rect x="46" y="220" width="40" height="20" rx="6" fill="#1E252F" stroke="#3A4554" stroke-width="1"/>',
        '<rect x="55" y="225" width="22" height="10" rx="5" fill="#333E4D"/>',
    ]
    back = [
        '<rect x="4" y="50" width="124" height="250" rx="20" fill="url(#ua-shell)" fill-opacity="0.50" stroke="#7FAEB3" stroke-width="1.4"/>',
        '<rect x="12" y="58" width="108" height="234" rx="14" fill="#BFE3E6" fill-opacity="0.35" stroke="#FFFFFF" stroke-opacity="0.55" stroke-width="1"/>',
        '<path d="M 118 170 L 118 250 Q 118 292 76 294 L 76 298 L 118 298 Z" fill="#FFFFFF" opacity="0.14"/>',
        '<circle cx="66" cy="272" r="12.5" fill="none" stroke="#7FAEB3" stroke-width="1.2"/>',
        f'<circle cx="66" cy="272" r="10" fill="{CARD}" stroke="#FFFFFF" stroke-width="1.6"/>',
    ]
    return [
        {"num": "①", "title": "透明前壳", "sub": "PC · 高透注塑", "svg": "\n".join(front)},
        {"num": "②", "title": "PCB + USB-A 插头", "sub": "MCU · 触点 · LED · 按键", "svg": "\n".join(pcb)},
        {"num": "③", "title": "透明后壳", "sub": "PC · 挂孔成型", "svg": "\n".join(back)},
    ]


# ------------------------------------------------------- exploded: 02 --------
def layers_usb_c():
    front = [
        '<rect x="12" y="52" width="108" height="246" rx="22" fill="url(#uc-body)" fill-opacity="0.82" stroke="#0B0E14" stroke-width="1.2"/>',
        '<rect x="14.4" y="54.4" width="103.2" height="241.2" rx="20" fill="none" stroke="#7C8A9D" stroke-opacity="0.5" stroke-width="1"/>',
        '<path d="M 12 140 L 96 52 L 122 52 L 38 200 Z" fill="#FFFFFF" opacity="0.08"/>',
        '<circle cx="66" cy="168" r="5.4" fill="#0B0E14" stroke="#566272" stroke-width="1"/>',
        '<circle cx="66" cy="204" r="17.5" fill="#0B0E14" stroke="#55637A" stroke-width="1.2"/>',
        f'<circle cx="66" cy="266" r="9" fill="{CARD}" stroke="#0B0E14" stroke-width="1.6"/>',
        '<circle cx="66" cy="266" r="12" fill="none" stroke="#566272" stroke-width="1" opacity="0.7"/>',
    ]
    keys = [
        '<rect x="42" y="224" width="48" height="34" rx="6" fill="#171D27" stroke="#333E4D" stroke-width="1"/>',
        '<circle cx="66" cy="168" r="7" fill="#FFB020" opacity="0.35" filter="url(#ledGlow)"/>',
        '<circle cx="66" cy="168" r="3.4" fill="#FFB020"/>',
        '<rect x="62" y="170" width="8" height="16" rx="2" fill="#E8D9B0" opacity="0.85"/>',
        '<circle cx="66" cy="204" r="17.5" fill="url(#uc-btn)" stroke="#55637A" stroke-width="1.4"/>',
        '<circle cx="66" cy="204" r="12" fill="none" stroke="#2DD4BF" stroke-opacity="0.6" stroke-width="1.2"/>',
        '<circle cx="66" cy="204" r="4.6" fill="#2DD4BF" opacity="0.9"/>',
    ]
    pcb = [
        '<defs>'
        '<linearGradient id="ucp-pcb" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#127568"/><stop offset="1" stop-color="#0A4A43"/></linearGradient>'
        '<linearGradient id="ucp-metal" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#8E98A5"/><stop offset="0.35" stop-color="#E8ECF1"/><stop offset="1" stop-color="#8E98A5"/></linearGradient>'
        '</defs>',
        '<rect x="38" y="0" width="56" height="58" rx="21" fill="url(#ucp-metal)" stroke="#69737F" stroke-width="1"/>',
        '<rect x="45" y="7" width="42" height="45" rx="15" fill="#10141B" stroke="#5A6572" stroke-width="0.8"/>',
        '<rect x="61.5" y="10" width="9" height="39" rx="4" fill="#C6CED7"/>',
        '<rect x="26" y="72" width="80" height="196" rx="7" fill="url(#ucp-pcb)" stroke="#0A443E" stroke-width="0.8"/>',
    ]
    for i in range(4):
        for sides in (0, 1):
            x = 36 + sides * 36 + i * 7
            pcb.append(f'<rect x="{x}" y="80" width="4.4" height="9" rx="1" fill="url(#ua-gold)"/>')
    pcb += [
        '<rect x="52" y="122" width="28" height="28" rx="3" fill="#161B23" stroke="#2C3542" stroke-width="1"/>',
        '<rect x="94" y="154" width="8" height="16" rx="1.5" fill="#1B222C"/>',
        '<rect x="34" y="176" width="10" height="5" rx="1" fill="#C9A85A"/>',
        '<circle cx="66" cy="168" r="3.4" fill="#FFB020"/>',
        '<circle cx="66" cy="204" r="11" fill="none" stroke="#D9B65C" stroke-width="1.6"/>',
        f'<circle cx="66" cy="266" r="10" fill="{CARD}"/>',
    ]
    back = [
        '<rect x="12" y="52" width="108" height="246" rx="22" fill="url(#uc-body)" stroke="#0B0E14" stroke-width="1.2"/>',
        '<rect x="14.4" y="54.4" width="103.2" height="241.2" rx="20" fill="none" stroke="#7C8A9D" stroke-opacity="0.40" stroke-width="1"/>',
        '<path d="M 12 196 L 56 152 L 60 152 L 12 212 Z" fill="#FFFFFF" opacity="0.06"/>',
        '<circle cx="66" cy="266" r="12" fill="none" stroke="#566272" stroke-width="1" opacity="0.7"/>',
        f'<circle cx="66" cy="266" r="9" fill="{CARD}" stroke="#0B0E14" stroke-width="1.8"/>',
    ]
    return [
        {"num": "①", "title": "阳极铝前壳", "sub": "6063 铝 · 喷砂氧化", "svg": "\n".join(front)},
        {"num": "②", "title": "触控键 + 导光柱", "sub": "电容触控 · LED 导光", "svg": "\n".join(keys)},
        {"num": "③", "title": "PCB + USB-C 插头", "sub": "MCU · 触点 · 天线", "svg": "\n".join(pcb)},
        {"num": "④", "title": "阳极铝后壳", "sub": "6063 铝 · 挂孔成型", "svg": "\n".join(back)},
    ]


# ------------------------------------------------------- exploded: 03 --------
def layers_card():
    face = [
        '<rect x="0" y="0" width="250" height="154" rx="16" fill="url(#cd-face)" stroke="#070A0F" stroke-width="1.2"/>',
        '<rect x="1.4" y="1.4" width="247.2" height="151.2" rx="14.8" fill="none" stroke="#FFFFFF" stroke-opacity="0.14" stroke-width="1"/>',
        f'<text x="22" y="48" font-family="{FONT_SANS}" font-size="23" font-weight="700" fill="#F6F8FB">LibreKey</text>',
        '<rect x="22" y="57" width="26" height="3" rx="1.5" fill="#2DD4BF"/>',
        f'<text x="22" y="79" font-family="{FONT_MONO}" font-size="7.6" letter-spacing="1.3" fill="#90A0B6">FIDO2 · NFC · PASSKEY</text>',
        '<circle cx="190" cy="84" r="3" fill="#5EEAD4"/>',
    ]
    for r in (8, 14, 20, 26):
        dx, dy = 0.643 * r, 0.766 * r
        face.append(f'<path d="M {190 + dx:.1f} {84 - dy:.1f} A {r} {r} 0 0 1 {190 + dx:.1f} {84 + dy:.1f}" fill="none" stroke="url(#cd-nfc)" stroke-width="2.8" stroke-linecap="round"/>')
    face += [
        '<rect x="22" y="105" width="52" height="22" rx="11" fill="#14B8A6" fill-opacity="0.16" stroke="#2DD4BF" stroke-opacity="0.55" stroke-width="1"/>',
        f'<text x="48" y="119.8" text-anchor="middle" font-family="{FONT_MONO}" font-size="9.5" font-weight="700" letter-spacing="1.2" fill="#7DF3E3">NFC</text>',
        f'<text x="84" y="120.5" font-family="{FONT_SANS}" font-size="10.5" fill="#95A3B7">贴靠手机或读卡器</text>',
        '<circle cx="224" cy="108" r="9.5" fill="#1C2432" stroke="#4F5E74" stroke-width="1.3"/>',
        '<circle cx="224" cy="132" r="2.8" fill="#FFB020"/>',
    ]
    inlay = [
        '<defs><linearGradient id="cda-sub" x1="0" y1="0" x2="1" y2="1">'
        '<stop offset="0" stop-color="#F2EEE3"/><stop offset="1" stop-color="#E2DCCE"/></linearGradient></defs>',
        '<rect x="0" y="0" width="250" height="154" rx="16" fill="url(#cda-sub)" stroke="#CFC8B8" stroke-width="1.2"/>',
        '<g fill="none" stroke="#C98A3C" stroke-width="2.2" opacity="0.9">'
        '<rect x="12" y="12" width="226" height="130" rx="11"/>'
        '<rect x="21" y="21" width="208" height="112" rx="8"/>'
        '<rect x="30" y="30" width="190" height="94" rx="6"/></g>',
        '<line x1="30" y1="77" x2="108" y2="77" stroke="#C98A3C" stroke-width="1.8"/>',
        '<line x1="142" y1="77" x2="220" y2="77" stroke="#C98A3C" stroke-width="1.8"/>',
        '<rect x="108" y="62" width="34" height="30" rx="4" fill="#1B222C" stroke="#3A4352" stroke-width="1.2"/>',
        f'<text x="125" y="80" text-anchor="middle" font-family="{FONT_MONO}" font-size="7" fill="#9FB0C4">NFC</text>',
        '<path d="M 142 86 L 224 108 M 142 88 L 224 132" fill="none" stroke="#C98A3C" stroke-width="1.2" opacity="0.8"/>',
        '<circle cx="224" cy="108" r="3.6" fill="#D9B65C"/><circle cx="224" cy="132" r="3.2" fill="#D9B65C"/>',
    ]
    base = [
        '<rect x="0" y="0" width="250" height="154" rx="16" fill="#E3DED2" stroke="#C9C2B3" stroke-width="1.2"/>',
        '<rect x="8" y="8" width="234" height="138" rx="11" fill="none" stroke="#FFFFFF" stroke-opacity="0.65" stroke-width="1"/>',
        f'<text x="125" y="81" text-anchor="middle" font-family="{FONT_MONO}" font-size="8" letter-spacing="2.2" fill="#ABA391">LIBREKEY · BACK</text>',
    ]
    return [
        {"num": "①", "title": "哑光印刷面层", "sub": "丝印 · 触控按键 + LED 窗", "svg": "\n".join(face)},
        {"num": "②", "title": "NFC 天线 inlay", "sub": "铜线圈 + 芯片 + 焊盘", "svg": "\n".join(inlay)},
        {"num": "③", "title": "基材 / 背面层", "sub": "PC 卡基 · 背面印刷", "svg": "\n".join(base)},
    ]


# ------------------------------------------------------- exploded: 04 --------
def layers_terminal():
    labels = [["1", "2", "3"], ["4", "5", "6"], ["7", "8", "9"], ["✕", "0", "✓"]]
    front = [
        '<rect x="8" y="10" width="160" height="312" rx="24" fill="url(#tm-body)" fill-opacity="0.85" stroke="#090C11" stroke-width="1.2"/>',
        '<rect x="10.4" y="12.4" width="155.2" height="307.2" rx="22" fill="none" stroke="#8493A8" stroke-opacity="0.35" stroke-width="1"/>',
        '<rect x="68" y="5" width="40" height="11" rx="4.5" fill="#05070A" stroke="#4A5768" stroke-width="1"/>',
        '<rect x="20" y="46" width="136" height="66" rx="8" fill="#05090D" stroke="#33404F" stroke-width="1.5"/>',
        '<path d="M 28 104 L 86 52 L 104 52 L 46 108 Z" fill="#FFFFFF" opacity="0.06"/>',
        f'<text x="88" y="39" text-anchor="middle" font-family="{FONT_MONO}" font-size="8" letter-spacing="2.4" fill="#93A2B5">LIBREKEY</text>',
    ]
    for r, row in enumerate(labels):
        for c in range(3):
            x = 26 + c * 44
            y = 126 + r * 33
            front.append(f'<rect x="{x}" y="{y}" width="36" height="26" rx="7" fill="#0D1117" stroke="#4E5C6F" stroke-width="1"/>')
    front += [
        '<circle cx="88" cy="270" r="5.8" fill="none" stroke="#56647A" stroke-width="1"/>',
        '<circle cx="88" cy="298" r="11.5" fill="none" stroke="#55647A" stroke-width="1.1" opacity="0.55"/>',
        f'<circle cx="88" cy="298" r="8.5" fill="{CARD}" stroke="#0A0D12" stroke-width="1.6"/>',
    ]
    keys = [
        '<rect x="18" y="118" width="140" height="142" rx="10" fill="#1A2029" stroke="#2E3846" stroke-width="1"/>',
    ]
    for r, row in enumerate(labels):
        for c, lab in enumerate(row):
            x = 26 + c * 44
            y = 126 + r * 33
            if r == 3 and c == 0:
                fill, stroke, tfill = "#3B2A31", "#6E464D", "#F39A8F"
                weight = "600"
            elif r == 3 and c == 2:
                fill, stroke, tfill = "url(#tm-ok)", "#5EEAD4", "#F0FDFA"
                weight = "700"
            else:
                fill, stroke, tfill = "url(#tm-key)", "#4E5C6F", "#E8EDF4"
                weight = "600"
            keys.append(f'<rect x="{x}" y="{y}" width="36" height="26" rx="7" fill="{fill}" stroke="{stroke}" stroke-width="1"/>')
            keys.append(f'<text x="{x + 18}" y="{y + 17.6}" text-anchor="middle" font-family="{FONT_SANS}" font-size="13" font-weight="{weight}" fill="{tfill}">{lab}</text>')
    pcb = [
        '<defs>'
        '<linearGradient id="tmp-pcb" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#127568"/><stop offset="1" stop-color="#0A4A43"/></linearGradient>'
        '<linearGradient id="tmp-metal" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#EEF1F4"/><stop offset="1" stop-color="#9AA3AE"/></linearGradient>'
        '</defs>',
        '<rect x="16" y="36" width="144" height="256" rx="10" fill="url(#tmp-pcb)" stroke="#0A443E" stroke-width="1"/>',
        '<rect x="68" y="2" width="40" height="28" rx="6" fill="url(#tmp-metal)" stroke="#69737F" stroke-width="1"/>',
        '<rect x="74" y="6" width="28" height="5" rx="2.5" fill="#5A6572" opacity="0.7"/>',
        '<rect x="22" y="50" width="132" height="58" rx="6" fill="#0A0F14" stroke="#2E3A48" stroke-width="1"/>',
        '<rect x="26" y="54" width="124" height="50" rx="4" fill="url(#tm-screen)"/>',
        f'<text x="88" y="83" text-anchor="middle" font-family="{FONT_MONO}" font-size="8" letter-spacing="0.8" fill="#5EEAD4">128×64 OLED</text>',
        '<rect x="58" y="138" width="60" height="40" rx="4" fill="#161B23" stroke="#2C3542" stroke-width="1"/>',
        f'<text x="88" y="162" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" fill="#8B99AA">LK</text>',
    ]
    for r in range(4):
        for c in range(3):
            x = 32 + c * 42
            y = 204 + r * 18
            pcb.append(f'<rect x="{x}" y="{y}" width="12" height="5" rx="1" fill="#D9B65C"/><rect x="{x + 18}" y="{y}" width="12" height="5" rx="1" fill="#D9B65C"/>')
    pcb += [
        '<circle cx="88" cy="270" r="3.4" fill="#FFB020"/>',
        f'<circle cx="88" cy="298" r="9" fill="{CARD}"/>',
    ]
    back = [
        '<rect x="8" y="10" width="160" height="312" rx="24" fill="url(#tm-body)" stroke="#090C11" stroke-width="1.2"/>',
        '<rect x="10.4" y="12.4" width="155.2" height="307.2" rx="22" fill="none" stroke="#8493A8" stroke-opacity="0.30" stroke-width="1"/>',
        '<path d="M 8 122 L 104 10 L 138 10 L 42 160 Z" fill="#FFFFFF" opacity="0.05"/>',
        '<circle cx="88" cy="298" r="11.5" fill="none" stroke="#55647A" stroke-width="1.1" opacity="0.55"/>',
        f'<circle cx="88" cy="298" r="8.5" fill="{CARD}" stroke="#0A0D12" stroke-width="1.6"/>',
    ]
    return [
        {"num": "①", "title": "前壳", "sub": "PC+ABS · OLED 视窗", "svg": "\n".join(front)},
        {"num": "②", "title": "4×3 按键 + 硅胶垫", "sub": "12 键 · 硅胶复位", "svg": "\n".join(keys)},
        {"num": "③", "title": "PCB + OLED + USB-C", "sub": "主控 · 屏 · 连接器", "svg": "\n".join(pcb)},
        {"num": "④", "title": "后壳（挂孔）", "sub": "PC+ABS · 挂孔成型", "svg": "\n".join(back)},
    ]


# ------------------------------------------------------- exploded: 05 --------
def layers_coin():
    ring = [
        '<path fill-rule="evenodd" d="M 104 8 a 96 96 0 1 0 0 192 a 96 96 0 1 0 0 -192 Z M 104 28 a 76 76 0 1 0 0 152 a 76 76 0 1 0 0 -152 Z" fill="url(#cn-ring)" stroke="#77828F" stroke-width="1"/>',
        '<circle cx="104" cy="104" r="91" fill="none" stroke="#FFFFFF" stroke-opacity="0.35" stroke-width="1.2"/>',
        '<circle cx="104" cy="104" r="79.5" fill="none" stroke="#5E6977" stroke-opacity="0.5" stroke-width="1"/>',
        f'<circle cx="104" cy="20" r="7" fill="{CARD}" stroke="#6F7A88" stroke-width="1.3"/>',
    ]
    pcb = [
        '<defs><radialGradient id="cnp-pcb" cx="0.5" cy="0.42" r="0.62">'
        '<stop offset="0" stop-color="#127568"/><stop offset="1" stop-color="#0A4A43"/></radialGradient></defs>',
        '<circle cx="104" cy="104" r="74" fill="url(#cnp-pcb)" stroke="#0A443E" stroke-width="1.5"/>',
        '<circle cx="104" cy="104" r="67" fill="none" stroke="#C98A3C" stroke-width="2" opacity="0.85"/>',
        '<circle cx="104" cy="104" r="61" fill="none" stroke="#C98A3C" stroke-width="1.6" opacity="0.6"/>',
        '<rect x="132" y="78" width="22" height="16" rx="3" fill="#161B23" stroke="#2C3542" stroke-width="1"/>',
        '<circle cx="104" cy="52" r="6.5" fill="#FFB020" opacity="0.35" filter="url(#ledGlow)"/>',
        '<circle cx="104" cy="52" r="2.8" fill="#FFB020"/>',
        '<circle cx="104" cy="104" r="37" fill="none" stroke="#2DD4BF" stroke-width="2" opacity="0.9"/>',
        '<circle cx="104" cy="104" r="31" fill="url(#cn-btn)" stroke="#5C6B80" stroke-width="1.4"/>',
        '<circle cx="104" cy="99" r="6.5" fill="#E8EDF4"/>',
        '<path d="M 100 103 L 108 103 L 111.5 118 L 96.5 118 Z" fill="#E8EDF4"/>',
    ]
    back = [
        '<circle cx="104" cy="104" r="76" fill="url(#cn-face)" stroke="#0A0E14" stroke-width="2"/>',
        '<circle cx="104" cy="104" r="70" fill="none" stroke="#FFFFFF" stroke-opacity="0.10" stroke-width="1"/>',
        '<path d="M 42 60 A 74 74 0 0 1 144 38" fill="none" stroke="#FFFFFF" stroke-opacity="0.16" stroke-width="2" stroke-linecap="round"/>',
        f'<text x="104" y="108" text-anchor="middle" font-family="{FONT_MONO}" font-size="8" letter-spacing="2" fill="#8C99AC">LIBREKEY</text>',
    ]
    return [
        {"num": "①", "title": "金属外环", "sub": "不锈钢 · 挂孔", "svg": "\n".join(ring)},
        {"num": "②", "title": "圆形 PCB + 触控键", "sub": "BLE/NFC 天线 · 环灯", "svg": "\n".join(pcb)},
        {"num": "③", "title": "背盖", "sub": "PC+ABS 底盖", "svg": "\n".join(back)},
    ]


VIEW_EXTRAS = {
    "usb_a": {
        "side": side_usb_a, "layers": layers_usb_a,
        "width_label": "18 mm", "height_label": "52 mm", "thickness_label": "8.5 mm",
        "explode_scale": 0.80, "explode_gap": 40,
    },
    "usb_c": {
        "side": side_usb_c, "layers": layers_usb_c,
        "width_label": "17 mm", "height_label": "42 mm", "thickness_label": "7.5 mm",
        "explode_scale": 0.80, "explode_gap": 26,
    },
    "card": {
        "side": side_card, "layers": layers_card,
        "width_label": "85.6 mm", "height_label": "54 mm", "thickness_label": "0.84 mm",
        "explode_scale": 0.72, "explode_gap": 26,
    },
    "terminal": {
        "side": side_terminal, "layers": layers_terminal,
        "width_label": "44 mm", "height_label": "80 mm", "thickness_label": "12 mm",
        "explode_scale": 0.72, "explode_gap": 24,
    },
    "coin": {
        "side": side_coin, "layers": layers_coin,
        "width_label": "Ø 38 mm", "height_label": None, "thickness_label": "8.5 mm",
        "explode_scale": 0.82, "explode_gap": 36,
    },
}

for _d in DEVICES:
    _d.update(VIEW_EXTRAS[_d["key"]])
    _d["layers"] = _d["layers"]()


# ----------------------------------------------------- engineering sheet ----
def build_views(d: dict) -> str:
    W, H = 760, 1056
    p = []
    p.append(f'<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{W}" height="{H}" viewBox="0 0 {W} {H}">')
    p.append(shared_defs())
    p.append(d["defs"])
    p.append(f'<rect width="{W}" height="{H}" fill="{PAPER}"/>')
    p.append(f'<rect width="{W}" height="{H}" fill="url(#p-grid)"/>')
    # header
    p.append(f'<rect x="48" y="36" width="4" height="40" rx="2" fill="{TEAL}"/>')
    p.append(f'<text x="64" y="55" font-family="{FONT_SANS}" font-size="21" font-weight="700" fill="{INK}">LibreKey · {d["name"]}</text>')
    p.append(f'<text x="64" y="74" font-family="{FONT_MONO}" font-size="9" letter-spacing="1.3" fill="{FAINT}">{d["num"]} / 05 · {d["en"]} · VIEWS &amp; DIMENSIONS</text>')
    p.append(f'<rect x="572" y="38" width="140" height="28" rx="14" fill="#E4F4F2" stroke="#8FD8CF" stroke-width="1.2"/>')
    p.append(f'<text x="642" y="56" text-anchor="middle" font-family="{FONT_SANS}" font-size="10.5" letter-spacing="0.6" fill="#0B7268">正视图 · 侧视图 · 爆炸图</text>')

    # ---------- panel A: front + side with dimensions ----------
    p.append(f'<rect x="48" y="94" width="664" height="472" rx="20" fill="{CARD}" stroke="{CARD_EDGE}" stroke-width="1.2" filter="url(#cardShadow)"/>')
    p.append(f'<text x="68" y="121" font-family="{FONT_SANS}" font-size="11.5" font-weight="600" fill="#55606F">A · 正视图 + 侧视图（尺寸标注，单位 mm，参考值；厚度方向示意放大）</text>')
    side_svg, sw, sh = d["side"]()

    if d["key"] == "card":
        fs_ = 0.86
        f_cx, f_cy = 222.0, 350.0
        s_cx, s_cy = 505.0, 350.0
        cap_y = 250.0
        bottom_a = f_cy + d["h"] * fs_ / 2
    else:
        fs_ = min(0.9, 270.0 / d["h"])
        bottom_a = 494.0
        f_cx, s_cx = 226.0, 562.0
        f_cy = bottom_a - d["h"] * fs_ / 2
        s_cy = bottom_a - sh * fs_ / 2
        cap_y = 196.0

    fw, fh = d["w"] * fs_, d["h"] * fs_
    sw_s, sh_s = sw * fs_, sh * fs_
    p.append(f'<g transform="translate({f_cx - fw / 2:.2f},{f_cy - fh / 2:.2f}) scale({fs_:.4f})">\n{d["svg"]}\n</g>')
    p.append(f'<g transform="translate({s_cx - sw_s / 2:.2f},{s_cy - sh_s / 2:.2f}) scale({fs_:.4f})">\n{side_svg}\n</g>')
    p.append(f'<text x="{f_cx:.1f}" y="{cap_y:.1f}" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" letter-spacing="1.2" fill="{FAINT}">正视图 FRONT</text>')
    p.append(f'<text x="{s_cx:.1f}" y="{cap_y:.1f}" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" letter-spacing="1.2" fill="{FAINT}">侧视图 SIDE</text>')

    # dimensions
    if d["height_label"]:
        p.append(dim_v(f_cx - fw / 2 - 26, f_cy - fh / 2, f_cy + fh / 2, d["height_label"], f_cx - fw / 2))
    p.append(dim_h(f_cx - fw / 2, f_cx + fw / 2, bottom_a + 26, d["width_label"], bottom_a))
    if d["key"] == "card":
        strip_half = 7 * fs_
        p.append(dim_small_v(s_cx + sw_s / 2 + 22, s_cy - strip_half, s_cy + strip_half, d["thickness_label"], s_cx + sw_s / 2))
    else:
        p.append(dim_small_h(s_cx - sw_s / 2, s_cx + sw_s / 2, bottom_a + 26, d["thickness_label"], bottom_a))

    # ---------- panel B: exploded view ----------
    p.append(f'<rect x="48" y="582" width="664" height="428" rx="20" fill="{CARD}" stroke="{CARD_EDGE}" stroke-width="1.2" filter="url(#cardShadow)"/>')
    p.append(f'<text x="68" y="608" font-family="{FONT_SANS}" font-size="11.5" font-weight="600" fill="#55606F">B · 爆炸图（沿厚度方向分层，从左到右为外侧 → 内侧）</text>')
    layers = d["layers"]
    n = len(layers)
    sb, gap = d["explode_scale"], d["explode_gap"]
    lw, lh = d["w"] * sb, d["h"] * sb
    total = n * lw + (n - 1) * gap
    x_start = 380.0 - total / 2
    cyb = 786.0
    top, bot = cyb - lh / 2, cyb + lh / 2
    p.append(f'<g stroke="#D2CBBD" stroke-width="1" stroke-dasharray="4 4">')
    p.append(f'<line x1="{x_start:.1f}" y1="{top:.1f}" x2="{x_start + total:.1f}" y2="{top:.1f}"/>')
    p.append(f'<line x1="{x_start:.1f}" y1="{bot:.1f}" x2="{x_start + total:.1f}" y2="{bot:.1f}"/>')
    p.append(f'<line x1="{x_start - 14:.1f}" y1="{cyb:.1f}" x2="{x_start + total + 14:.1f}" y2="{cyb:.1f}"/>')
    p.append('</g>')
    for i, layer in enumerate(layers):
        cx = x_start + lw / 2 + i * (lw + gap)
        tx = cx - d["w"] * sb / 2
        ty = cyb - d["h"] * sb / 2
        p.append(f'<g filter="url(#cardShadow)" transform="translate({tx:.2f},{ty:.2f}) scale({sb:.3f})">\n{layer["svg"]}\n</g>')
        ly = bot + 30
        p.append(f'<text x="{cx:.1f}" y="{ly:.1f}" text-anchor="middle" font-family="{FONT_SANS}" font-size="11.5" font-weight="600" fill="{INK}">{layer["num"]} {layer["title"]}</text>')
        p.append(f'<text x="{cx:.1f}" y="{ly + 16:.1f}" text-anchor="middle" font-family="{FONT_SANS}" font-size="9.5" fill="{FAINT}">{layer["sub"]}</text>')

    p.append(f'<text x="{W / 2:.0f}" y="1036" text-anchor="middle" font-family="{FONT_MONO}" font-size="9" letter-spacing="1.1" fill="#9A9FA9">LIBREKEY · CONCEPT VIEWS · DIMENSIONS FOR REFERENCE ONLY · NOT TO SCALE</text>')
    p.append('</svg>')
    return "\n".join(p)


VIEWS_SIZE = (760, 1056)

OVERVIEW_SIZE = (1600, 948)
SINGLE_SIZE = (640, 892)


def find_chrome() -> str | None:
    import os
    import shutil

    cands = [
        os.environ.get("CHROME", ""),
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
        shutil.which("google-chrome") or "",
        shutil.which("chromium") or "",
        shutil.which("msedge") or "",
    ]
    for c in cands:
        if c and Path(c).exists():
            return c
    return None


def rasterize(svg: Path, png: Path, w: int, h: int, chrome: str) -> bool:
    import subprocess

    cmd = [
        chrome, "--headless=new", "--disable-gpu", "--hide-scrollbars",
        "--force-device-scale-factor=2", f"--window-size={w},{h}",
        f"--screenshot={png}", svg.resolve().as_uri(),
    ]
    try:
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
    except Exception:
        return False
    return png.exists()


def main() -> None:
    import sys

    OUT.mkdir(parents=True, exist_ok=True)
    jobs = [(OUT / "overview.svg", OUT / "overview.png", *OVERVIEW_SIZE)]
    (OUT / "overview.svg").write_text(build_overview() + "\n", encoding="utf-8")
    for d in DEVICES:
        svg = OUT / f'{d["file"]}.svg'
        svg.write_text(build_single(d) + "\n", encoding="utf-8")
        jobs.append((svg, OUT / f'{d["file"]}.png', *SINGLE_SIZE))
        vsvg = OUT / f'{d["file"]}-views.svg'
        vsvg.write_text(build_views(d) + "\n", encoding="utf-8")
        jobs.append((vsvg, OUT / f'{d["file"]}-views.png', *VIEWS_SIZE))
    print(f"wrote {1 + 2 * len(DEVICES)} SVG files to {OUT}")
    if "--no-png" in sys.argv:
        return
    chrome = find_chrome()
    if not chrome:
        print("chrome/chromium not found; skipped PNG previews (SVG only)")
        return
    ok = sum(rasterize(svg, png, w, h, chrome) for svg, png, w, h in jobs)
    print(f"rasterized {ok}/{len(jobs)} PNG previews with {chrome}")


if __name__ == "__main__":
    main()