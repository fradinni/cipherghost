#!/bin/bash
# Renders the application and tray icons from SVG sources (needs Inkscape).
set -euo pipefail
cd "$(dirname "$0")/.."

command -v inkscape >/dev/null 2>&1 ||
	{ echo "error: Inkscape is required to render the icons (install the 'inkscape' package)" >&2; exit 1; }

OUT=src-tauri/icons
SRC=build/icon-src
mkdir -p "$OUT" "$SRC"

GHOST='M20 88 V46 C20 25.5 33.5 11 50 11 C66.5 11 80 25.5 80 46 V88 Q80 94 75 90.5 L70 86.5 Q65 83 60 86.5 L55 90.5 Q50 94 45 90.5 L40 86.5 Q35 83 30 86.5 L25 90.5 Q20 94 20 88 Z'

# Application icon: dark ghost on a yellow rounded square.
cat > "$SRC/app.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#FFD21F"/>
      <stop offset="1" stop-color="#FFC400"/>
    </linearGradient>
  </defs>
  <rect x="16" y="16" width="480" height="480" rx="108" fill="url(#bg)"/>
  <g transform="translate(96 92) scale(3.2)">
    <path d="$GHOST" fill="#1C1E30"/>
    <ellipse cx="39.5" cy="45" rx="5.6" ry="8.2" fill="#FFCC00"/>
    <ellipse cx="60.5" cy="45" rx="5.6" ry="8.2" fill="#FFCC00"/>
  </g>
</svg>
EOF

# Tray icons: ghost silhouette with an outline readable on light and dark panels.
tray() {
	local name="$1" body="$2" badge="${3:-}"
	local badge_svg=""
	if [ -n "$badge" ]; then
		badge_svg="<circle cx=\"80\" cy=\"80\" r=\"17\" fill=\"$badge\" stroke=\"#15172A\" stroke-width=\"5\"/>"
	fi
	cat > "$SRC/tray-$name.svg" <<EOF
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
  <path d="$GHOST" fill="$body" stroke="#15172A" stroke-width="5" stroke-linejoin="round"/>
  <ellipse cx="39.5" cy="45" rx="5.6" ry="8.2" fill="#15172A"/>
  <ellipse cx="60.5" cy="45" rx="5.6" ry="8.2" fill="#15172A"/>
  $badge_svg
</svg>
EOF
}
tray connected "#FFCC00"
tray disconnected "#B9BBD3"
tray connecting "#B9BBD3" "#FFCC00"
tray blocked "#B9BBD3" "#E5484D"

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
