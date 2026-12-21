#!/bin/sh
# Draws the README's pictures anew: docs/view.png and docs/view.gif.
#
#   docs/picture.sh
#
# Nothing is recorded. A test paints the screens with the viewer's own
# code, one for each step of a short talk between a lead and two workers
# (`the_pictures_in_the_readme` in src/view/ui.rs), and writes them as SVG.
# rsvg-convert and ImageMagick turn those into the two files.
set -eu
cd "$(dirname "$0")/.."
out=target/pictures
cargo test --quiet -- --ignored the_pictures_in_the_readme >/dev/null
for frame in "$out"/frame-*.svg; do
    rsvg-convert --width 1000 "$frame" -o "${frame%.svg}.png"
done
last=$(ls "$out"/frame-*.svg | tail -1)
# The still is the last screen, twice as fine.
rsvg-convert --width 2000 "$last" -o docs/view.png
# 0.9 s a step; the last screen stays for 5 s more.
magick -delay 90 "$out"/frame-*.png -delay 500 "${last%.svg}.png" \
    -loop 0 -layers Optimize docs/view.gif
ls -l docs/view.png docs/view.gif
