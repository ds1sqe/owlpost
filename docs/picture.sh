#!/bin/sh
# Draws the README's pictures anew, docs/view.png and docs/view.gif, and
# docs/social-preview.png, the card a link to the repository is shown with
# (GitHub takes it by hand: Settings, Social preview).
#
#   docs/picture.sh
#
# Nothing is recorded. A test paints the screens with the viewer's own
# code, one for each step of a short talk between a lead and two workers and
# of what a reader does with the mouse (`the_pictures_in_the_readme` in
# src/view/ui.rs), and writes them as SVG: `frame-<number>-<wait>.svg`, the
# wait in hundredths of a second. rsvg-convert and ImageMagick turn those
# into the files.
set -eu
cd "$(dirname "$0")/.."
out=target/pictures
cargo test --quiet -- --ignored the_pictures_in_the_readme >/dev/null
set --
for frame in "$out"/frame-*.svg; do
    rsvg-convert --width 1000 "$frame" -o "${frame%.svg}.png"
    wait=${frame##*-}
    set -- "$@" -delay "${wait%.svg}" "${frame%.svg}.png"
done
# The still is the last screen, twice as fine.
rsvg-convert --width 2000 "$frame" -o docs/view.png
magick "$@" -loop 0 -layers Optimize docs/view.gif
# The card: what owl is, beside the last screen.
cp docs/view.png "$out/still.png"
cat >"$out/card.svg" <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1280 640" font-family="'JetBrains Mono', 'DejaVu Sans Mono', 'Liberation Mono', Menlo, Consolas, monospace">
<rect width="1280" height="640" fill="#16181d"/>
<rect x="64" y="84" width="286" height="82" fill="#f0c674"/>
<text x="81" y="144" font-size="59" font-weight="bold" fill="#16181d" textLength="252">owlpost</text>
<g font-size="38" font-weight="bold" fill="#e6e8ea">
<text x="64" y="252" textLength="377">A post office for</text>
<text x="64" y="299" textLength="355">AI coding agents</text>
</g>
<g font-size="21" fill="#9a9da3">
<text x="64" y="362" textLength="428">Claude Code and Codex CLI sessions</text>
<text x="64" y="390" textLength="428">on one machine message each other.</text>
<text x="64" y="444" textLength="466">mailboxes · broadcasts · worker lanes</text>
<text x="64" y="472" textLength="302">chat rooms to read along</text>
</g>
<text x="64" y="534" font-size="23" font-weight="bold" fill="#5fb3c4" textLength="303">$ cargo install owlpost</text>
<svg x="600" y="40" width="640" height="560" viewBox="0 0 640 560">
<image width="900" height="756" xlink:href="still.png"/>
</svg>
<rect x="600" y="40" width="640" height="560" fill="none" stroke="#4a4d54"/>
</svg>
EOF
rsvg-convert --width 1280 "$out/card.svg" -o docs/social-preview.png
ls -l docs/*.png docs/*.gif
