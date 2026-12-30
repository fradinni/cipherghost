#!/bin/bash
# Renders the CipherGhost application and tray icons from SVG sources (needs Inkscape).
set -euo pipefail
cd "$(dirname "$0")/.."

command -v inkscape >/dev/null 2>&1 ||
	{ echo "error: Inkscape is required to render the icons (install the 'inkscape' package)" >&2; exit 1; }

OUT=src-tauri/icons
SRC=build/icon-src
mkdir -p "$OUT" "$SRC"

# Ghost silhouette in a 100x100 box (same as docs/brand/cipherghost-icon.svg).
GHOST='M50 9C29.6 9 18 25.5 18 46v24c0 10.5 6.2 18.5 14.5 18.5 6 0 8.2-5.2 13-5.2s7 6.7 14.5 6.7c8.6 0 12.6-5.6 20.5-3.2-3.6-5-1.5-11.3-1.5-19.3V46C79 25.5 70.4 9 50 9z'
MASK_BG='#0B1114'

# Application icon: mint ghost with a dark mask band on a dark rounded square.
cat > "$SRC/app.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#16232A"/>
      <stop offset="1" stop-color="#0B1114"/>
    </linearGradient>
    <radialGradient id="glow" cx="0.5" cy="0.45" r="0.5">
      <stop offset="0" stop-color="#2DD4BF" stop-opacity="0.28"/>
      <stop offset="1" stop-color="#2DD4BF" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="body" x1="0" y1="0" x2="0.35" y2="1">
      <stop offset="0" stop-color="#7AF0DE"/>
      <stop offset="1" stop-color="#14B8A6"/>
    </linearGradient>
  </defs>
  <rect x="16" y="16" width="480" height="480" rx="112" fill="url(#bg)"/>
  <circle cx="256" cy="240" r="220" fill="url(#glow)"/>
  <g transform="translate(76 66) scale(3.6)">
    <path d="$GHOST" fill="url(#body)"/>
    <rect x="27" y="37" width="46" height="18" rx="9" fill="$MASK_BG"/>
    <rect x="35.5" y="43.6" width="10" height="4.8" rx="2.4" fill="#7AF0DE"/>
    <rect x="54.5" y="43.6" width="10" height="4.8" rx="2.4" fill="#7AF0DE"/>
  </g>
</svg>
EOF

# Tray icons: ghost silhouette with a dark outline readable on light and dark panels.
tray() {
	local name="$1" body="$2" badge="${3:-}"
	local badge_svg=""
	if [ -n "$badge" ]; then
		badge_svg="<circle cx=\"80\" cy=\"80\" r=\"17\" fill=\"$badge\" stroke=\"$MASK_BG\" stroke-width=\"5\"/>"
	fi
	cat > "$SRC/tray-$name.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
  <path d="$GHOST" fill="$body" stroke="$MASK_BG" stroke-width="5" stroke-linejoin="round"/>
  <rect x="27" y="37" width="46" height="18" rx="9" fill="$MASK_BG"/>
  <rect x="35.5" y="43.6" width="10" height="4.8" rx="2.4" fill="$body"/>
  <rect x="54.5" y="43.6" width="10" height="4.8" rx="2.4" fill="$body"/>
  $badge_svg
</svg>
EOF
}
tray connected "#2DD4BF"
tray disconnected "#B5C3C9"
tray connecting "#B5C3C9" "#F4B740"
tray blocked "#B5C3C9" "#F2646E"

render() { inkscape "$1" --export-type=png --export-filename="$2" -w "$3" -h "$3" >/dev/null 2>&1; }

render "$SRC/app.svg" "$OUT/icon.png" 512
render "$SRC/app.svg" "$OUT/32x32.png" 32
render "$SRC/app.svg" "$OUT/64x64.png" 64
render "$SRC/app.svg" "$OUT/128x128.png" 128
render "$SRC/app.svg" "$OUT/128x128@2x.png" 256
render "$SRC/app.svg" "$OUT/256x256.png" 256
cp "$SRC/app.svg" "$OUT/icon.svg"
for s in connected disconnected connecting blocked; do
	render "$SRC/tray-$s.svg" "$OUT/tray-$s.png" 64
done
echo "Icons written to $OUT"
